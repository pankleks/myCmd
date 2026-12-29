import { api, errorMessage } from '../filesystem/api';
import type { Column, FileEntry, PanelState, Root } from '../filesystem/types';
import { globToRegExp } from '../utils/glob';
import { splitPath } from '../utils/paths';
import { MAX_FOLDER_SORTS, type FolderSort } from '../utils/config';
import {
  archiveLocation,
  locationKey,
  parseLocation,
  providerFor,
  isLocalPath,
  searchSessions,
  searchSession,
  cancelSearch,
  type SearchSession,
} from '../filesystem/providers';
export type Side = 'left' | 'right';
export function createPanel(): PanelState {
  // Not deep: proxying every entry makes each sort and filter several times
  // slower in large folders. Replace the array (or an entry) to update it.
  let entries: FileEntry[] = $state.raw([]);
  const state: PanelState = $state({
    path: '',
    get entries() {
      return entries;
    },
    set entries(value) {
      entries = value;
    },
    cursor: 0,
    selected: new Set(),
    sort: { column: 'name', direction: 'asc' },
    showHidden: false,
    loading: false,
    revision: 0,
    get visibleRows(): Row[] {
      return visible;
    },
  });
  const visible: Row[] = $derived(buildRows(state));
  return state;
}
export const commander = $state({
  activePanel: 'left' as Side,
  left: createPanel(),
  right: createPanel(),
  roots: [] as Root[],
  quickFind: null as { side: Side; query: string; matched: boolean } | null,
});
/** Sort order chosen per folder; folders without an entry sort by name, ascending. */
export const sortMemory = $state({ byPath: {} as Record<string, FolderSort> });
function savedSort(path: string): FolderSort {
  const saved = sortMemory.byPath[path];
  return saved ? { ...saved } : { column: 'name', direction: 'asc' };
}
export interface Row extends FileEntry {
  parentEntry?: boolean;
}
const collator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: 'base',
});
export function rows(panel: PanelState): Row[] {
  return panel.visibleRows ?? buildRows(panel);
}

export function previewEntry(panel: PanelState): Row | undefined {
  const searching = !!searchSession(panel.path);
  if (
    // Entries are stale while navigating elsewhere, not during a refresh.
    (panel.loading && !searching && panel.loadingPath !== panel.path) ||
    (!isLocalPath(panel.path) &&
      !searching &&
      parseLocation(panel.path).kind !== 'sftp')
  )
    return;
  const entry = rows(panel)[panel.cursor];
  return entry?.parentEntry ? undefined : entry;
}

function buildRows(panel: PanelState): Row[] {
  // Read reactive state once: a tracked read per comparison is most of the
  // sort time in large folders.
  const { showHidden } = panel;
  const { column, direction } = panel.sort;
  const sign = direction === 'asc' ? 1 : -1;
  const items: Row[] = panel.entries
    .filter((e) => showHidden || !e.hidden)
    .sort((a, b) => {
      const directory =
        Number(b.type === 'directory') - Number(a.type === 'directory');
      if (directory) return directory;
      const cmp =
        column === 'size' || column === 'modified'
          ? (a[column] ?? 0) - (b[column] ?? 0)
          : collator.compare(a[column], b[column]);
      return (cmp || collator.compare(a.name, b.name)) * sign;
    });
  if (panel.parent)
    items.unshift({
      name: '..',
      path: panel.parent,
      type: 'directory',
      extension: '',
      size: 0,
      hidden: false,
      directoryTarget: true,
      parentEntry: true,
    });
  return items;
}
/**
 * The rows are about to be replaced by other ones, so keys must not act on
 * them. A refresh of the same folder keeps its rows usable.
 */
export function navigating(panel: PanelState) {
  return (
    panel.loading &&
    (panel.loadingPath !== panel.path || !!searchSession(panel.path))
  );
}
export async function load(
  panel: PanelState,
  path = panel.path || '~',
  focusPath?: string,
) {
  void cancelSearch(panel.path).catch(() => {});
  const revision = ++panel.revision;
  const oldIndex = panel.cursor;
  const oldCursor = rows(panel)[oldIndex]?.path;
  panel.loading = true;
  panel.loadingPath = path;
  panel.error = undefined;
  try {
    const location = parseLocation(path);
    if (
      location.kind === 'archive' &&
      location.directory &&
      !location.directory.endsWith('/')
    )
      location.directory += '/';
    if (location.kind === 'search') {
      panel.path = path;
      panel.parent = searchSession(path)?.returnPath;
      panel.entries = [];
      panel.selected = new Set();
    }
    // Each assignment re-filters and re-sorts every row, so assigning per batch
    // is O(n²) over a large search: show the first batch, then at most ~3/s.
    const streamed: FileEntry[] = [];
    let timer: ReturnType<typeof setTimeout> | undefined;
    const show = () => {
      timer = undefined;
      if (revision === panel.revision) panel.entries = [...streamed];
    };
    const result = await providerFor(location)
      .list(location, (entries) => {
        if (revision !== panel.revision) return;
        const first = streamed.length === 0;
        streamed.push(...entries);
        if (first) show();
        else timer ??= setTimeout(show, 300);
      })
      .finally(() => clearTimeout(timer));
    if (revision !== panel.revision) return;
    const same = panel.path === result.path;
    // The cursor may have moved while the list was read. A repeated search
    // starts with empty rows, so there an unmoved cursor means the old item.
    const currentIndex = panel.cursor;
    const current =
      location.kind === 'search' && currentIndex === oldIndex
        ? oldCursor
        : rows(panel)[currentIndex]?.path;
    panel.path = result.path;
    panel.parent = result.parent;
    if (location.kind !== 'search') panel.sort = savedSort(result.path);
    panel.entries = result.entries;
    panel.skippedEntries = result.skippedEntries ?? 0;
    panel.warnings = result.warnings ?? [];
    const existingPaths = new Set(result.entries.map((entry) => entry.path));
    panel.selected = same
      ? new Set([...panel.selected].filter((p) => existingPaths.has(p)))
      : new Set();
    const index = rows(panel).findIndex(
      (e) => e.path === (focusPath ?? (same ? current : undefined)),
    );
    // When the cursor item is gone (deleted, moved), stay at the same row.
    const visible = rows(panel).length;
    panel.cursor =
      index >= 0
        ? index
        : same
          ? Math.min(currentIndex, Math.max(0, visible - 1))
          : 0;
  } catch (error) {
    if (revision === panel.revision) panel.error = errorMessage(error);
    return error;
  } finally {
    if (revision === panel.revision) panel.loading = false;
  }
}
/** The folder and file name of a local or SFTP path to a file. */
function fileLocation(path: string) {
  const location = parseLocation(path);
  if (location.kind !== 'local' && location.kind !== 'sftp') return;
  // A trailing separator names a folder: a missing one is an error.
  if (/[\\/]$/.test(location.path)) return;
  const split = splitPath(location.path);
  if (!split) return;
  return {
    name: split.name,
    parent:
      location.kind === 'local'
        ? split.parent
        : locationKey({ ...location, path: split.parent }),
  };
}

/**
 * Opens a folder typed or pasted into the location bar. When the path cannot
 * be opened as a folder (a file, or a name that does not exist), opens its
 * parent folder instead, with the cursor on that name when it is there.
 * Returns the original error when the parent cannot be opened either.
 */
export async function openLocation(panel: PanelState, path: string) {
  const loading = load(panel, path);
  const revision = panel.revision;
  const failure = await loading;
  // Whoever went elsewhere meanwhile must not be pulled away from there.
  if (!failure || revision !== panel.revision) return;
  const target = fileLocation(path);
  if (!target) return failure;
  const parent = load(panel, target.parent);
  const parentRevision = panel.revision;
  const parentFailure = await parent;
  if (parentRevision !== panel.revision) return;
  if (parentFailure) {
    // The panel stays where it was; show why the typed path failed.
    panel.error = errorMessage(failure);
    return failure;
  }
  // Hidden names are not in the rows while hidden files are off.
  const index = rows(panel).findIndex(
    (row) => !row.parentEntry && row.name === target.name,
  );
  if (index >= 0) panel.cursor = index;
}

export function toggle(panel: PanelState, row?: Row) {
  if (!row || row.parentEntry) return;
  const next = new Set(panel.selected);
  if (next.has(row.path)) next.delete(row.path);
  else next.add(row.path);
  panel.selected = next;
}

export type SelectionMode = 'extend' | 'shrink';

export function invertSelection(panel: PanelState) {
  const visiblePaths = rows(panel)
    .filter((row) => !row.parentEntry)
    .map((row) => row.path);
  panel.selected = new Set(
    visiblePaths.filter((path) => !panel.selected.has(path)),
  );
}

export function selectByGlob(
  panel: PanelState,
  pattern: string,
  mode: SelectionMode,
) {
  const matcher = globToRegExp(pattern);
  const matchingPaths = rows(panel)
    .filter((row) => !row.parentEntry && matcher.test(row.name))
    .map((row) => row.path);
  const next = new Set(panel.selected);
  for (const path of matchingPaths) {
    if (mode === 'extend') next.add(path);
    else next.delete(path);
  }
  panel.selected = next;
}

export const dirSizing = $state({ paths: [] as string[], cancelling: false });
const sizingInFlight = new Map<
  string,
  { promise: Promise<number>; id: string }
>();
const measuredDirectories = new WeakSet<FileEntry>();

export async function cancelDirectorySizing() {
  if (!dirSizing.paths.length || dirSizing.cancelling) return;
  dirSizing.cancelling = true;
  try {
    const ids = [...sizingInFlight.values()].map((request) => request.id);
    for (let offset = 0; offset < ids.length; offset += 64)
      await api.cancelDirectorySizing(ids.slice(offset, offset + 64));
  } finally {
    dirSizing.cancelling = false;
  }
}

export async function measureDirectory(panel: PanelState, row?: Row) {
  if (dirSizing.cancelling) return;
  if (!row || row.parentEntry || row.type !== 'directory') return;
  if (!isLocalPath(row.path)) return;
  if (measuredDirectories.has(row)) return;
  const revision = panel.revision;
  let pending = sizingInFlight.get(row.path);
  try {
    if (!pending) {
      const id = crypto.randomUUID();
      pending = { id, promise: api.measureDirectory(row.path, id) };
      sizingInFlight.set(row.path, pending);
      dirSizing.paths = [...dirSizing.paths, row.path];
    }
    const size = await pending.promise;
    if (panel.revision !== revision) return;
    const index = panel.entries.findIndex((e) => e.path === row.path);
    if (index >= 0) {
      const current = rows(panel)[panel.cursor]?.path;
      const entry = { ...panel.entries[index], size };
      const next = [...panel.entries];
      next[index] = entry;
      panel.entries = next;
      measuredDirectories.add(entry);
      panel.cursor = Math.max(
        0,
        rows(panel).findIndex((item) => item.path === current),
      );
    }
  } catch {
    // Keep showing <DIR> when the size cannot be computed.
  } finally {
    if (pending && sizingInFlight.get(row.path) === pending) {
      sizingInFlight.delete(row.path);
      dirSizing.paths = dirSizing.paths.filter((p) => p !== row.path);
    }
  }
}
export function sources(panel: PanelState): Row[] {
  const visible = rows(panel);
  return panel.selected.size
    ? visible.filter((e) => panel.selected.has(e.path) && !e.parentEntry)
    : visible.filter((e, i) => i === panel.cursor && !e.parentEntry);
}
export async function open(panel: PanelState, row?: Row) {
  if (!row || navigating(panel)) return;
  const session = searchSession(panel.path);
  if (session) {
    if (row.parentEntry) {
      await load(panel, session.returnPath, session.focusPath);
      return;
    }
    let parent = row.path.replace(/[\\/][^\\/]+[\\/]?$/, '') || '/';
    if (/^[a-z]:$/i.test(parent)) parent += '\\';
    await load(panel, parent, row.path);
    return;
  }
  const archive = archiveLocation(row);
  if (archive) {
    await load(panel, locationKey(archive));
    return;
  }
  if (row.directoryTarget) {
    const current = parseLocation(panel.path);
    const focus =
      row.parentEntry && current.kind === 'archive' && !current.directory
        ? current.archivePath
        : row.parentEntry
          ? panel.path
          : undefined;
    await load(panel, row.path, focus);
  } else
    try {
      if (!isLocalPath(row.path))
        throw new Error(
          'Opening remote or archived files is not supported. Download the file to a local folder first.',
        );
      await api.open(row.path);
    } catch (error) {
      panel.error = errorMessage(error);
    }
}
export async function startSearch(
  panel: PanelState,
  root: string,
  pattern: string,
  text?: string,
  largest?: SearchSession['largest'],
) {
  const id = crypto.randomUUID();
  const previous = searchSession(panel.path);
  searchSessions.set(id, {
    root,
    pattern,
    text,
    largest,
    returnPath: previous?.returnPath ?? panel.path,
    focusPath: previous?.focusPath ?? rows(panel)[panel.cursor]?.path,
  });
  if (largest) panel.sort = { column: 'size', direction: 'desc' };
  await load(panel, locationKey({ kind: 'search', sessionId: id }));
}
export async function leaveSearch(panel: PanelState) {
  const session = searchSession(panel.path);
  if (session) await load(panel, session.returnPath, session.focusPath);
}
export function sort(panel: PanelState, column: Column) {
  const next: FolderSort = {
    column,
    direction:
      panel.sort.column === column && panel.sort.direction === 'asc'
        ? 'desc'
        : 'asc',
  };
  if (!panel.path || searchSession(panel.path)) {
    applySort(panel, next);
    return;
  }
  // Re-insert so the most recently sorted folders survive the size cap.
  const { [panel.path]: _, ...rest } = sortMemory.byPath;
  const byPath =
    next.column === 'name' && next.direction === 'asc'
      ? rest
      : { ...rest, [panel.path]: next };
  const keys = Object.keys(byPath);
  for (const key of keys.slice(0, keys.length - MAX_FOLDER_SORTS))
    delete byPath[key];
  sortMemory.byPath = byPath;
  applySort(panel, next);
  for (const other of [commander.left, commander.right])
    if (other !== panel && other.path === panel.path)
      applySort(other, { ...next });
}
function applySort(panel: PanelState, next: FolderSort) {
  const current = rows(panel)[panel.cursor]?.path;
  panel.sort = next;
  panel.cursor = Math.max(
    0,
    rows(panel).findIndex((e) => e.path === current),
  );
}

const FOLD_EXTRA: Record<string, string> = {
  ł: 'l',
  ø: 'o',
  æ: 'ae',
  œ: 'oe',
  ß: 'ss',
  đ: 'd',
};

function fold(text: string): string {
  return text
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[łøæœßđ]/g, (char) => FOLD_EXTRA[char] ?? char);
}

export function matchQuickFind(panel: PanelState, query: string): number {
  const prefix = fold(query);
  const list = rows(panel);
  let directoryFallback = -1;
  for (let i = 0; i < list.length; i++) {
    const entry = list[i];
    if (entry.parentEntry) continue;
    if (!fold(entry.name).startsWith(prefix)) continue;
    if (entry.type === 'directory') {
      if (directoryFallback < 0) directoryFallback = i;
    } else {
      return i;
    }
  }
  return directoryFallback;
}

export function quickFindAppend(side: Side, char: string) {
  const panel = commander[side];
  const current =
    commander.quickFind?.side === side ? commander.quickFind.query : '';
  const query = (current + char).slice(0, 64);
  const index = matchQuickFind(panel, query);
  if (index >= 0) {
    panel.cursor = index;
    commander.quickFind = { side, query, matched: true };
  } else {
    commander.quickFind = { side, query, matched: false };
  }
}

export function quickFindBackspace() {
  const active = commander.quickFind;
  if (!active) return;
  const query = active.query.slice(0, -1);
  if (!query) {
    commander.quickFind = { ...active, query, matched: true };
    return;
  }
  const panel = commander[active.side];
  const index = matchQuickFind(panel, query);
  if (index >= 0) {
    panel.cursor = index;
    commander.quickFind = { side: active.side, query, matched: true };
  } else {
    commander.quickFind = { side: active.side, query, matched: false };
  }
}

export function quickFindClose() {
  commander.quickFind = null;
}
