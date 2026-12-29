import { invoke } from '@tauri-apps/api/core';
import { api } from './api';
import { listen } from '@tauri-apps/api/event';
import { SvelteMap } from 'svelte/reactivity';
import type { DiskItem, DiskItemKind, FileEntry, Listing } from './types';

export type PanelLocation =
  | { kind: 'local'; path: string }
  | { kind: 'archive'; archivePath: string; directory: string }
  | { kind: 'sftp'; connectionId: string; path: string }
  | { kind: 'ftp' | 'smb' | 'nfs'; connectionId: string; path: string }
  | { kind: 'search'; sessionId: string };

export interface ContentProvider {
  list(
    location: PanelLocation,
    onBatch?: (entries: FileEntry[]) => void,
  ): Promise<Listing>;
}

export interface SearchSession {
  root: string;
  pattern: string;
  text?: string;
  /** Found by Disk usage: a fixed list instead of a search. */
  largest?: { kind: DiskItemKind; items: DiskItem[] };
  returnPath: string;
  focusPath?: string;
  requestId?: string;
}
export const searchSessions = new Map<string, SearchSession>();
export function searchSession(path: string): SearchSession | undefined {
  const location = parseLocation(path);
  return location.kind === 'search'
    ? searchSessions.get(location.sessionId)
    : undefined;
}
export async function cancelSearch(path: string) {
  const requestId = searchSession(path)?.requestId;
  if (requestId) await invoke('cancel_search', { requestId });
}
async function listLargest(
  location: PanelLocation,
  session: SearchSession,
  items: DiskItem[],
): Promise<Listing> {
  const results = await Promise.allSettled(
    items.map((item) => api.properties(item.path)),
  );
  // Items deleted since then just leave the list.
  const failed = results.flatMap((result) =>
    result.status === 'rejected' && result.reason?.code !== 'not_found'
      ? [result.reason]
      : [],
  );
  return {
    path: locationKey(location),
    parent: session.returnPath,
    entries: results.flatMap((result, index) =>
      result.status === 'fulfilled'
        ? [
            {
              ...result.value,
              // As analyzed: a folder has no size of its own.
              size:
                result.value.type === 'directory'
                  ? items[index].size
                  : result.value.size,
              // The user asked for all of them.
              hidden: false,
              resource: { kind: 'local' as const, path: result.value.path },
            },
          ]
        : [],
    ),
    skippedEntries: failed.length,
    warnings: failed,
  };
}
export const searchProvider: ContentProvider = {
  async list(location, onBatch) {
    if (location.kind !== 'search')
      throw new Error('Expected search location.');
    const session = searchSessions.get(location.sessionId);
    if (!session) throw new Error('Search session no longer exists.');
    if (session.largest)
      return listLargest(location, session, session.largest.items);
    const requestId = crypto.randomUUID();
    session.requestId = requestId;
    const resourceEntries = (entries: FileEntry[]) =>
      entries.map((entry) => ({
        ...entry,
        resource: { kind: 'local' as const, path: entry.path },
      }));
    const unlisten = await listen<{ requestId: string; entries: FileEntry[] }>(
      'search-results',
      ({ payload }) => {
        if (payload.requestId === requestId)
          onBatch?.(resourceEntries(payload.entries));
      },
    );
    try {
      const result = await invoke<{
        root: string;
        entries: FileEntry[];
        skipped: number;
        limited: boolean;
        cancelled: boolean;
      }>('search_files', {
        root: session.root,
        pattern: session.pattern,
        text: session.text,
        requestId,
      });
      session.root = result.root;
      return {
        path: locationKey(location),
        parent: session.returnPath,
        entries: resourceEntries(result.entries),
        skippedEntries: result.skipped,
        warnings: [
          ...(result.skipped
            ? [
                {
                  code: 'search_skipped',
                  message: `${result.skipped} locations could not be read.`,
                },
              ]
            : []),
          ...(result.limited
            ? [
                {
                  code: 'search_limit',
                  message: 'Results limited to 50,000 entries.',
                },
              ]
            : []),
          ...(result.cancelled
            ? [
                {
                  code: 'search_cancelled',
                  message: 'Search cancelled; results are incomplete.',
                },
              ]
            : []),
        ],
      };
    } finally {
      unlisten();
      if (session.requestId === requestId) session.requestId = undefined;
    }
  },
};

const archivePrefix = 'archive:';
export const sftpNames = new SvelteMap<string, string>();
export function locationKey(location: PanelLocation): string {
  if (location.kind === 'search') return `search:${location.sessionId}`;
  if (location.kind === 'local') return location.path;
  if (location.kind === 'sftp')
    return `sftp:${encodeURIComponent(location.connectionId)}!/${encodeURIComponent(location.path)}`;
  if (location.kind === 'archive')
    return `${archivePrefix}${encodeURIComponent(location.archivePath)}!/${encodeURIComponent(location.directory)}`;
  throw new Error(`Provider ${location.kind} is not implemented yet.`);
}
export function parseLocation(path: string): PanelLocation {
  if (path.startsWith('sftp:')) {
    const separator = path.indexOf('!/', 5);
    if (separator < 0)
      throw new Error('Use Connections to open an SFTP location.');
    const connectionId = decodeURIComponent(path.slice(5, separator));
    const remotePath = decodeURIComponent(path.slice(separator + 2));
    if (
      !connectionId ||
      !remotePath.startsWith('/') ||
      remotePath.includes('\0')
    )
      throw new Error('Invalid SFTP location.');
    return { kind: 'sftp', connectionId, path: remotePath };
  }
  if (path.startsWith('search:'))
    return { kind: 'search', sessionId: path.slice(7) };
  if (!path.startsWith(archivePrefix)) return { kind: 'local', path };
  const separator = path.indexOf('!/', archivePrefix.length);
  if (separator < 0) throw new Error('Invalid archive location.');
  return {
    kind: 'archive',
    archivePath: decodeURIComponent(
      path.slice(archivePrefix.length, separator),
    ),
    directory: decodeURIComponent(path.slice(separator + 2)),
  };
}
export function isLocalPath(path: string): boolean {
  return (
    !path.startsWith(archivePrefix) &&
    !path.startsWith('search:') &&
    !path.startsWith('sftp:')
  );
}
export function locationLabel(path: string): string {
  const location = parseLocation(path);
  if (location.kind === 'sftp')
    return `SFTP · ${sftpNames.get(location.connectionId) ?? location.connectionId} — ${location.path}`;
  if (location.kind === 'search') {
    const session = searchSessions.get(location.sessionId);
    if (session?.largest)
      return `Largest ${session.largest.kind} — ${session.root}`;
    return session
      ? `Search: ${session.pattern}${session.text ? ` containing "${session.text}"` : ''} — ${session.root}`
      : 'Search results';
  }
  return location.kind === 'archive'
    ? `${location.archivePath}!/${location.directory}`
    : path;
}
export function parentFocus(path: string): string {
  const session = searchSession(path);
  if (session) return session.focusPath ?? session.returnPath;
  const location = parseLocation(path);
  return location.kind === 'archive' && !location.directory
    ? location.archivePath
    : path;
}
export const localProvider: ContentProvider = {
  async list(location) {
    if (location.kind !== 'local') throw new Error('Expected local location.');
    const result = await api.list(location.path);
    result.entries = result.entries.map((entry) => ({
      ...entry,
      resource: { kind: 'local', path: entry.path },
    }));
    return result;
  },
};
export const archiveProvider: ContentProvider = {
  async list(location) {
    if (location.kind !== 'archive')
      throw new Error('Expected archive location.');
    const result = await invoke<Listing>('list_archive', {
      archivePath: location.archivePath,
      directory: location.directory,
    });
    result.entries = result.entries.map((entry) => {
      const directory =
        location.directory +
        entry.name +
        (entry.type === 'directory' ? '/' : '');
      const resource: PanelLocation = { ...location, directory };
      return { ...entry, path: locationKey(resource), resource };
    });
    result.path = locationKey(location);
    result.parent = location.directory
      ? locationKey({
          ...location,
          directory: location.directory.replace(/[^/]+\/$/, ''),
        })
      : result.parent;
    return result;
  },
};
export const sftpProvider: ContentProvider = {
  async list(location) {
    if (location.kind !== 'sftp') throw new Error('Expected SFTP location.');
    const listing = await api.listSftp(location.connectionId, location.path);
    const resource = (path: string): PanelLocation => ({ ...location, path });
    return {
      ...listing,
      path: locationKey(resource(listing.path)),
      parent: listing.parent
        ? locationKey(resource(listing.parent))
        : undefined,
      entries: listing.entries.map((entry) => ({
        ...entry,
        path: locationKey(resource(entry.path)),
        resource: resource(entry.path),
      })),
    };
  },
};
export function providerFor(location: PanelLocation): ContentProvider {
  if (location.kind === 'search') return searchProvider;
  if (location.kind === 'local') return localProvider;
  if (location.kind === 'archive') return archiveProvider;
  if (location.kind === 'sftp') return sftpProvider;
  throw new Error(`Provider ${location.kind} is not implemented yet.`);
}
export function archiveLocation(entry: FileEntry): PanelLocation | undefined {
  if (!isLocalPath(entry.path) || entry.type !== 'file') return;
  if (!/\.(zip|7z)$/i.test(entry.name)) return;
  return { kind: 'archive', archivePath: entry.path, directory: '' };
}
