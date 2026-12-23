// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { FileEntry, Listing, PanelState } from '../filesystem/types';
import { api } from '../filesystem/api';
import {
  locationKey,
  searchProvider,
  searchSession,
  searchSessions,
} from '../filesystem/providers';
import { inReactiveRoot } from '../test/reactivity.svelte';
import {
  commander,
  cancelDirectorySizing,
  createPanel,
  dirSizing,
  invertSelection,
  load,
  matchQuickFind,
  measureDirectory,
  navigating,
  open,
  openLocation,
  quickFindAppend,
  quickFindBackspace,
  quickFindClose,
  rows,
  selectByGlob,
  sort,
  sources,
  toggle,
  startSearch,
  previewEntry,
  leaveSearch,
  sortMemory,
} from './commander.svelte';
import { MAX_FOLDER_SORTS } from '../utils/config';

vi.mock('../filesystem/api', () => ({
  api: {
    list: vi.fn(),
    listSftp: vi.fn(),
    open: vi.fn(),
    measureDirectory: vi.fn(),
    cancelDirectorySizing: vi.fn(),
  },
  errorMessage: (error: { message: string }) => error.message,
}));

function entry(name: string, options: Partial<FileEntry> = {}): FileEntry {
  return {
    name,
    path: `/home/${name}`,
    type: 'file',
    extension: 'txt',
    size: 0,
    hidden: false,
    directoryTarget: false,
    ...options,
  };
}
function panel(): PanelState {
  return {
    path: '/home',
    parent: '/',
    entries: [],
    cursor: 0,
    selected: new Set(),
    sort: { column: 'name', direction: 'asc' },
    showHidden: false,
    loading: false,
    revision: 0,
  };
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}
beforeEach(() => {
  vi.resetAllMocks();
  commander.left = panel();
  commander.right = panel();
  sortMemory.byPath = {};
});

describe('search result navigation', () => {
  it('allows previewing streamed search results while the search is still running', async () => {
    const p = panel();
    const result = entry('match', { path: '/home/nested/match' });
    const pending = deferred<{
      path: string;
      parent: string;
      entries: FileEntry[];
    }>();
    const listing = vi
      .spyOn(searchProvider, 'list')
      .mockImplementation((location, onBatch) => {
        onBatch?.([result]);
        return pending.promise.then((value) => ({
          ...value,
          path: `search:${location.kind === 'search' ? location.sessionId : ''}`,
        }));
      });
    try {
      const searching = startSearch(p, '/home', '*');
      expect(p.loading).toBe(true);
      p.cursor = 1;
      expect(previewEntry(p)?.path).toBe(result.path);
      p.cursor = 0;
      expect(previewEntry(p)).toBeUndefined();
      pending.resolve({ path: '', parent: '/home', entries: [result] });
      await searching;
      expect(p.loading).toBe(false);
    } finally {
      listing.mockRestore();
    }
  });
  it('shows the first search batch at once and groups later batches', async () => {
    vi.useFakeTimers();
    const p = panel();
    const pending = deferred<{
      path: string;
      parent: string;
      entries: FileEntry[];
    }>();
    let onBatch: ((entries: FileEntry[]) => void) | undefined;
    const listing = vi
      .spyOn(searchProvider, 'list')
      .mockImplementation((location, batch) => {
        onBatch = batch;
        return pending.promise.then((value) => ({
          ...value,
          path: `search:${location.kind === 'search' ? location.sessionId : ''}`,
        }));
      });
    try {
      const searching = startSearch(p, '/home', '*');
      const batch = (i: number) => [
        entry(`match${i}`, { path: `/home/match${i}` }),
      ];
      await vi.waitFor(() => expect(onBatch).toBeDefined());
      onBatch?.(batch(0));
      expect(p.entries).toHaveLength(1);
      for (let i = 1; i < 100; i++) onBatch?.(batch(i));
      expect(p.entries).toHaveLength(1);
      vi.advanceTimersByTime(300);
      expect(p.entries).toHaveLength(100);
      pending.resolve({ path: '', parent: '/home', entries: p.entries });
      await searching;
      expect(p.entries).toHaveLength(100);
    } finally {
      listing.mockRestore();
      vi.useRealTimers();
    }
  });
  it('does not preview stale entries during a regular directory load or archive contents', () => {
    const p = panel();
    p.entries = [entry('old')];
    p.cursor = 1;
    expect(previewEntry(p)?.name).toBe('old');
    p.loading = true;
    expect(previewEntry(p)).toBeUndefined();
    p.loadingPath = p.path;
    expect(previewEntry(p)?.name).toBe('old');
    p.loading = false;
    p.path = 'archive:test.zip!/';
    expect(previewEntry(p)).toBeUndefined();
  });
  it.each(['file', 'directory'] as const)(
    'Enter locates a %s result in its containing directory',
    async (type) => {
      const p = panel();
      const result = entry('match', {
        path: '/home/nested/match',
        type,
        directoryTarget: type === 'directory',
      });
      const listing = vi
        .spyOn(searchProvider, 'list')
        .mockImplementation(async (location) => ({
          path: `search:${location.kind === 'search' ? location.sessionId : ''}`,
          parent: '/home',
          entries: [result],
        }));
      await startSearch(p, '/home', '*');
      expect(searchSession(p.path)?.pattern).toBe('*');
      toggle(p, rows(p)[1]);
      expect(sources(p)[0].path).toBe(result.path);
      vi.mocked(api.list).mockResolvedValue({
        path: '/home/nested',
        parent: '/home',
        entries: [result],
      });
      await open(p, rows(p)[1]);
      expect(api.list).toHaveBeenCalledWith('/home/nested');
      expect(rows(p)[p.cursor].path).toBe(result.path);
      expect(api.open).not.toHaveBeenCalled();
      listing.mockRestore();
    },
  );
  it('returns to the original directory and restores its cursor', async () => {
    const p = panel();
    const original = entry('original');
    p.entries = [original];
    p.cursor = 1;
    const listing = vi
      .spyOn(searchProvider, 'list')
      .mockImplementation(async (location) => ({
        path: `search:${location.kind === 'search' ? location.sessionId : ''}`,
        parent: '/home',
        entries: [],
      }));
    await startSearch(p, '/home', '*.exe', 'needle');
    expect(searchSession(p.path)?.text).toBe('needle');
    vi.mocked(api.list).mockResolvedValue({
      path: '/home',
      parent: '/',
      entries: [original],
    });
    await leaveSearch(p);
    expect(p.path).toBe('/home');
    expect(rows(p)[p.cursor].path).toBe(original.path);
    listing.mockRestore();
  });
});

describe('reload cursor', () => {
  it('stays on the same row when the cursor item disappears', async () => {
    const p = panel();
    p.entries = ['a', 'b', 'c', 'd'].map((name) => entry(name));
    p.cursor = 3; // '..' is row 0, so this is 'c'
    vi.mocked(api.list).mockResolvedValue({
      path: '/home',
      parent: '/',
      entries: ['a', 'b', 'd'].map((name) => entry(name)),
    });
    await load(p);
    expect(rows(p)[p.cursor].name).toBe('d');
    vi.mocked(api.list).mockResolvedValue({
      path: '/home',
      parent: '/',
      entries: [entry('a')],
    });
    await load(p);
    expect(rows(p)[p.cursor].name).toBe('a');
  });

  it('keeps a cursor moved during the refresh, and the rows usable', async () => {
    const p = panel();
    p.entries = ['a', 'b', 'c'].map((name) => entry(name));
    p.cursor = 1;
    let finish!: (listing: Listing) => void;
    vi.mocked(api.list).mockReturnValue(
      new Promise((resolve) => (finish = resolve)),
    );
    const refresh = load(p);
    expect(p.loading).toBe(true);
    expect(navigating(p)).toBe(false);
    p.cursor = 3; // 'c'
    finish({
      path: '/home',
      parent: '/',
      entries: ['a', 'aa', 'b', 'c'].map((name) => entry(name)),
    });
    await refresh;
    expect(rows(p)[p.cursor].name).toBe('c');

    const away = load(p, '/elsewhere');
    expect(navigating(p)).toBe(true);
    finish({ path: '/elsewhere', entries: [] });
    await away;
  });
});

describe('location bar paths', () => {
  const folder: Listing = {
    path: '/home',
    parent: '/',
    entries: [
      entry('notes.txt'),
      entry('docs', { type: 'directory', directoryTarget: true }),
    ],
  };
  function listing(files: Record<string, Listing>) {
    vi.mocked(api.list).mockImplementation(async (path: string) => {
      if (files[path]) return files[path];
      throw { code: 'io_error', message: `Not a directory: ${path}` };
    });
  }

  it('opens the folder of a pasted file path with the cursor on the file', async () => {
    listing({ '/home': folder });
    const p = panel();
    p.path = '/elsewhere';
    expect(await openLocation(p, '/home/notes.txt')).toBeUndefined();
    expect(p.path).toBe('/home');
    expect(p.error).toBeUndefined();
    expect(rows(p)[p.cursor].name).toBe('notes.txt');
  });

  it('opens the folder of a missing file at the first row', async () => {
    listing({ '/home': folder });
    const p = panel();
    p.path = '/elsewhere';
    p.cursor = 2;
    expect(await openLocation(p, '/home/missing.txt')).toBeUndefined();
    expect(p.path).toBe('/home');
    expect(p.error).toBeUndefined();
    expect(p.cursor).toBe(0);
  });

  it('shows the error for a missing folder written with a trailing separator', async () => {
    listing({ '/home': folder });
    const p = panel();
    p.path = '/elsewhere';
    for (const path of ['/home/Documnts/', '/home/Documnts\\']) {
      expect(await openLocation(p, path)).toEqual({
        code: 'io_error',
        message: `Not a directory: ${path}`,
      });
      expect(p.error).toBe(`Not a directory: ${path}`);
      expect(p.path).toBe('/elsewhere');
    }
    expect(api.list).not.toHaveBeenCalledWith('/home');
  });

  it('does not leave the folder opened while a wrong path was still loading', async () => {
    listing({ '/home': folder, '/data': { path: '/data', entries: [] } });
    const answer = vi.mocked(api.list).getMockImplementation()!;
    for (const slow of ['/home/missing.txt', '/home']) {
      let release = () => {};
      vi.mocked(api.list).mockImplementation(async (path: string) => {
        if (path === slow) await new Promise<void>((r) => (release = r));
        return answer(path);
      });
      const p = panel();
      p.path = '/elsewhere';
      const opening = openLocation(p, '/home/missing.txt');
      await vi.waitFor(() => expect(api.list).toHaveBeenCalledWith(slow));
      await load(p, '/data');
      release();
      expect(await opening).toBeUndefined();
      expect(p.path).toBe('/data');
      expect(p.error).toBeUndefined();
      vi.mocked(api.list).mockClear();
    }
  });

  it('keeps the original error and folder when the parent cannot be opened', async () => {
    listing({ '/home': folder });
    const p = panel();
    p.path = '/elsewhere';
    const path = '/nowhere/notes.txt';
    expect(await openLocation(p, path)).toEqual({
      code: 'io_error',
      message: `Not a directory: ${path}`,
    });
    expect(p.error).toBe(`Not a directory: ${path}`);
    expect(p.path).toBe('/elsewhere');
    expect(api.list).toHaveBeenLastCalledWith('/nowhere');
  });

  it('opens the remote folder of a pasted SFTP file path', async () => {
    vi.mocked(api.listSftp).mockImplementation(async (_, path: string) => {
      if (path !== '/data') throw { message: 'Not a folder' };
      return {
        path: '/data',
        parent: '/',
        entries: [entry('report.pdf', { path: '/data/report.pdf' })],
      };
    });
    const p = panel();
    const remote = (path: string) =>
      locationKey({ kind: 'sftp', connectionId: 'c1', path });
    expect(await openLocation(p, remote('/data/report.pdf'))).toBeUndefined();
    expect(p.path).toBe(remote('/data'));
    expect(rows(p)[p.cursor].path).toBe(remote('/data/report.pdf'));
  });

  it('opens folders as before', async () => {
    listing({ '/home': folder });
    const p = panel();
    expect(await openLocation(p, '/home')).toBeUndefined();
    expect(api.list).toHaveBeenCalledExactlyOnceWith('/home');
  });
});

describe('sorting and selection', () => {
  it('caches reactive rows across cursor and selection changes', () => {
    inReactiveRoot(() => {
      const p = createPanel();
      p.entries = [entry('b'), entry('a')];
      const visible = rows(p);
      expect(visible.map((item) => item.name)).toEqual(['a', 'b']);
      p.cursor = 1;
      p.selected = new Set(['/home/a']);
      expect(rows(p)).toBe(visible);
      p.sort = { column: 'name', direction: 'desc' };
      expect(rows(p)).not.toBe(visible);
      expect(rows(p).map((item) => item.name)).toEqual(['b', 'a']);
    });
  });

  it('invalidates cached rows for visibility and relevant entry changes', () => {
    const p = createPanel();
    p.entries = [
      entry('a', { hidden: true }),
      entry('b', { size: 2 }),
      entry('c', { size: 1 }),
    ];
    expect(rows(p).map((item) => item.name)).toEqual(['b', 'c']);
    p.showHidden = true;
    expect(rows(p)).toHaveLength(3);
    p.sort = { column: 'size', direction: 'asc' };
    expect(rows(p).map((item) => item.name)).toEqual(['a', 'c', 'b']);
    // Entries are not deep state: replace the array to change one.
    p.entries = p.entries.map((item) =>
      item.name === 'b' ? { ...item, size: 0 } : item,
    );
    expect(rows(p).map((item) => item.name)).toEqual(['a', 'b', 'c']);
  });
  it('keeps entries as plain objects, not deep state proxies', () => {
    const p = createPanel();
    const original = entry('a');
    p.entries = [original];
    expect(p.entries[0]).toBe(original);
  });
  it.each(['name', 'extension', 'size', 'modified'] as const)(
    'keeps parent and directories first when sorting %s in both directions',
    (column) => {
      const p = panel();
      p.entries = [
        entry('file10', { size: 10, extension: 'z', modified: 10 }),
        entry('file2', { size: 2, extension: 'a', modified: 2 }),
        entry('z-dir', { type: 'directory' }),
      ];
      for (const direction of ['asc', 'desc'] as const) {
        p.sort = { column, direction };
        expect(rows(p).map((e) => e.name)).toEqual([
          '..',
          'z-dir',
          ...(direction === 'asc' ? ['file2', 'file10'] : ['file10', 'file2']),
        ]);
      }
    },
  );
  it('preserves cursor identity while changing sort order', () => {
    const p = panel();
    p.entries = [entry('a', { size: 3 }), entry('b', { size: 1 })];
    p.cursor = 1;
    sort(p, 'size');
    expect(rows(p)[p.cursor].name).toBe('a');
    sort(p, 'size');
    expect(p.sort.direction).toBe('desc');
    expect(rows(p)[p.cursor].name).toBe('a');
  });
  it('uses selection before cursor and never operates on the synthetic parent', () => {
    const p = panel();
    p.entries = [entry('a'), entry('b')];
    toggle(p, rows(p)[0]);
    toggle(p, undefined);
    expect(sources(p)).toEqual([]);
    p.cursor = 1;
    expect(sources(p).map((e) => e.name)).toEqual(['a']);
    toggle(p, rows(p)[2]);
    expect(sources(p).map((e) => e.name)).toEqual(['b']);
    toggle(p, rows(p)[2]);
    expect(sources(p).map((e) => e.name)).toEqual(['a']);
  });
  it('hides hidden items unless the panel shows them', () => {
    const p = panel();
    p.parent = undefined;
    p.entries = [entry('.secret', { hidden: true })];
    expect(rows(p)).toEqual([]);
    p.showHidden = true;
    expect(rows(p).map((e) => e.name)).toEqual(['.secret']);
  });
  it('remembers the sort order per folder', async () => {
    const p = panel();
    const listing = (path: string) =>
      vi.mocked(api.list).mockResolvedValueOnce({
        path,
        parent: '/',
        entries: [],
      });
    sort(p, 'size');
    sort(p, 'size');
    expect(sortMemory.byPath).toEqual({
      '/home': { column: 'size', direction: 'desc' },
    });
    listing('/tmp');
    await load(p, '/tmp');
    expect(p.sort).toEqual({ column: 'name', direction: 'asc' });
    listing('/home');
    await load(p, '/home');
    expect(p.sort).toEqual({ column: 'size', direction: 'desc' });
  });
  it('forgets a folder sorted back to the default order', () => {
    const p = panel();
    p.sort = { column: 'name', direction: 'desc' };
    sortMemory.byPath = { '/home': { column: 'name', direction: 'desc' } };
    sort(p, 'name');
    expect(p.sort).toEqual({ column: 'name', direction: 'asc' });
    expect(sortMemory.byPath).toEqual({});
  });
  it('keeps only the most recently sorted folders', () => {
    sortMemory.byPath = Object.fromEntries(
      Array.from({ length: MAX_FOLDER_SORTS }, (_, i) => [
        `/f${i}`,
        { column: 'size', direction: 'asc' } as const,
      ]),
    );
    sort(panel(), 'modified');
    const keys = Object.keys(sortMemory.byPath);
    expect(keys).toHaveLength(MAX_FOLDER_SORTS);
    expect(keys[0]).toBe('/f1');
    expect(keys.at(-1)).toBe('/home');
  });
  it('does not remember sort orders for search results', () => {
    const p = panel();
    searchSessions.set('sort-test', {
      root: '/home',
      pattern: '*',
      returnPath: '/home',
    });
    p.path = locationKey({ kind: 'search', sessionId: 'sort-test' });
    try {
      sort(p, 'size');
      expect(p.sort.column).toBe('size');
      expect(sortMemory.byPath).toEqual({});
    } finally {
      searchSessions.delete('sort-test');
    }
  });
  it('applies a new folder order to the other panel in the same folder', () => {
    commander.left.entries = [entry('a')];
    commander.right.entries = [entry('a')];
    sort(commander.left, 'size');
    expect(commander.right.sort.column).toBe('size');
  });
  it('keeps panel state independent', () => {
    commander.right.path = '/tmp';
    commander.left.entries = [entry('a')];
    commander.right.entries = [entry('a')];
    toggle(commander.left, rows(commander.left)[1]);
    commander.left.showHidden = true;
    sort(commander.left, 'size');
    expect(commander.right.selected.size).toBe(0);
    expect(commander.right.showHidden).toBe(false);
    expect(commander.right.sort.column).toBe('name');
  });
  it('inverts only current rows and never selects the parent entry', () => {
    const p = panel();
    const a = entry('a');
    const b = entry('b');
    p.entries = [a, b];
    p.selected = new Set([a.path]);

    invertSelection(p);
    expect(p.selected).toEqual(new Set([b.path]));
    expect(p.selected.has('/')).toBe(false);
    invertSelection(p);
    expect(p.selected).toEqual(new Set([a.path]));
  });
  it('extends and shrinks selection by glob, including matching directories', () => {
    const p = panel();
    const folder = entry('tools.exe', { type: 'directory' });
    const executable = entry('app.EXE');
    const readme = entry('README');
    p.entries = [folder, executable, readme];
    p.selected = new Set([readme.path]);

    selectByGlob(p, '*.exe', 'extend');
    expect(p.selected).toEqual(
      new Set([folder.path, executable.path, readme.path]),
    );
    selectByGlob(p, '*.exe', 'shrink');
    expect(p.selected).toEqual(new Set([readme.path]));
  });
  it('uses *.* to select all current entries, including extensionless names', () => {
    const p = panel();
    p.entries = [
      entry('folder', { type: 'directory' }),
      entry('README'),
      entry('app.exe'),
    ];

    selectByGlob(p, '*.*', 'extend');
    expect(p.selected).toEqual(new Set(p.entries.map((item) => item.path)));
  });
});

describe('quick find', () => {
  function setup() {
    commander.left.entries = [
      entry('packdir', { type: 'directory' }),
      entry('package.txt'),
      entry('other.txt'),
    ];
    commander.left.cursor = 0;
    commander.quickFind = null;
  }
  function rowIndex(name: string) {
    return rows(commander.left).findIndex((e) => e.name === name);
  }
  it('jumps to the best matching file before any directory', () => {
    setup();
    for (const char of 'pack') quickFindAppend('left', char);
    expect(commander.quickFind).toEqual({
      side: 'left',
      query: 'pack',
      matched: true,
    });
    expect(commander.left.cursor).toBe(rowIndex('package.txt'));
  });
  it('falls back to a directory when no file matches', () => {
    setup();
    for (const char of 'packd') quickFindAppend('left', char);
    expect(commander.quickFind?.matched).toBe(true);
    expect(commander.left.cursor).toBe(rowIndex('packdir'));
  });
  it('keeps the query open without moving on no match', () => {
    setup();
    for (const char of 'zzz') quickFindAppend('left', char);
    expect(commander.quickFind).toEqual({
      side: 'left',
      query: 'zzz',
      matched: false,
    });
    expect(commander.left.cursor).toBe(0);
  });
  it('skips the synthetic parent entry', () => {
    const p = panel();
    p.entries = [entry('.gitignore')];
    expect(matchQuickFind(p, '.')).toBe(
      rows(p).findIndex((e) => e.name === '.gitignore'),
    );
  });
  it('ignores Polish diacritics when matching', () => {
    const p = panel();
    p.entries = [entry('łódka.txt')];
    expect(matchQuickFind(p, 'lod')).toBe(
      rows(p).findIndex((e) => e.name === 'łódka.txt'),
    );
  });
  it('backspace keeps an empty query open without moving the cursor', () => {
    setup();
    quickFindAppend('left', 'p');
    quickFindAppend('left', 'a');
    expect(commander.quickFind?.query).toBe('pa');
    quickFindBackspace();
    expect(commander.quickFind?.query).toBe('p');
    const cursor = commander.left.cursor;
    quickFindBackspace();
    expect(commander.quickFind).toEqual({
      side: 'left',
      query: '',
      matched: true,
    });
    expect(commander.left.cursor).toBe(cursor);
    quickFindBackspace();
    expect(commander.quickFind).toEqual({
      side: 'left',
      query: '',
      matched: true,
    });
    expect(commander.left.cursor).toBe(cursor);
    quickFindAppend('left', 'o');
    expect(commander.quickFind?.query).toBe('o');
    expect(commander.left.cursor).toBe(rowIndex('other.txt'));
  });
  it('closes explicitly', () => {
    setup();
    quickFindAppend('left', 'p');
    quickFindClose();
    expect(commander.quickFind).toBeNull();
  });
});

describe('directory sizing', () => {
  it('cancels active sizing once and leaves cancelled sizes unchanged', async () => {
    const result = deferred<number>();
    const cancellation = deferred<void>();
    vi.mocked(api.measureDirectory).mockReturnValue(result.promise);
    vi.mocked(api.cancelDirectorySizing).mockReturnValue(cancellation.promise);
    const p = createPanel();
    p.entries = [entry('directory', { type: 'directory', size: 0 })];
    const pending = measureDirectory(p, rows(p)[0]);
    const cancelling = cancelDirectorySizing();
    await cancelDirectorySizing();
    await measureDirectory(p, rows(p)[0]);
    expect(api.cancelDirectorySizing).toHaveBeenCalledTimes(1);
    expect(api.cancelDirectorySizing).toHaveBeenCalledWith([
      vi.mocked(api.measureDirectory).mock.calls[0][1],
    ]);
    expect(api.measureDirectory).toHaveBeenCalledTimes(1);
    cancellation.resolve();
    await cancelling;
    result.reject({ code: 'cancelled', message: 'Directory sizing cancelled' });
    await pending;
    expect(p.entries[0].size).toBe(0);
    expect(dirSizing.paths).toEqual([]);
    expect(dirSizing.cancelling).toBe(false);
  });

  it('allows retrying a cancelled measurement and cancellation transport failures', async () => {
    const p = createPanel();
    p.entries = [entry('cancelled', { type: 'directory', size: 0 })];
    vi.mocked(api.measureDirectory)
      .mockRejectedValueOnce({ code: 'cancelled', message: 'cancelled' })
      .mockResolvedValueOnce(512);
    await measureDirectory(p, rows(p)[0]);
    expect(p.entries[0].size).toBe(0);
    await measureDirectory(p, rows(p)[0]);
    expect(p.entries[0].size).toBe(512);
    const pendingResult = deferred<number>();
    p.entries = [entry('pending', { type: 'directory', size: 0 })];
    vi.mocked(api.measureDirectory).mockReturnValue(pendingResult.promise);
    const pending = measureDirectory(p, rows(p)[0]);
    vi.mocked(api.cancelDirectorySizing).mockRejectedValueOnce(
      new Error('IPC failed'),
    );
    await expect(cancelDirectorySizing()).rejects.toThrow('IPC failed');
    expect(dirSizing.cancelling).toBe(false);
    pendingResult.resolve(0);
    await pending;
    await cancelDirectorySizing();
    expect(api.cancelDirectorySizing).toHaveBeenCalledTimes(1);
  });
  it('shares one sizing request and updates both panels displaying the same directory', async () => {
    const result = deferred<number>();
    vi.mocked(api.measureDirectory).mockReturnValue(result.promise);
    const left = createPanel();
    const right = createPanel();
    left.entries = [entry('shared', { type: 'directory' })];
    right.entries = [entry('shared', { type: 'directory' })];
    const first = measureDirectory(left, rows(left)[0]);
    const second = measureDirectory(right, rows(right)[0]);
    expect(api.measureDirectory).toHaveBeenCalledTimes(1);
    result.resolve(4096);
    await Promise.all([first, second]);
    expect(left.entries[0].size).toBe(4096);
    expect(right.entries[0].size).toBe(4096);
  });

  it('ignores a stale panel without discarding the other panel shared sizing result', async () => {
    const result = deferred<number>();
    vi.mocked(api.measureDirectory).mockReturnValue(result.promise);
    const left = createPanel();
    const right = createPanel();
    left.entries = [entry('shared', { type: 'directory', size: 0 })];
    right.entries = [entry('shared', { type: 'directory', size: 0 })];
    const first = measureDirectory(left, rows(left)[0]);
    const second = measureDirectory(right, rows(right)[0]);
    left.revision++;
    result.resolve(4096);
    await Promise.all([first, second]);
    expect(left.entries[0].size).toBe(0);
    expect(right.entries[0].size).toBe(4096);
    expect(api.measureDirectory).toHaveBeenCalledTimes(1);
  });
  it('preserves cursor identity when measured sizes reorder rows', async () => {
    const p = createPanel();
    p.entries = [
      entry('a', { type: 'directory', size: 0 }),
      entry('b', { type: 'directory', size: 1 }),
    ];
    p.sort = { column: 'size', direction: 'asc' };
    p.cursor = 1;
    vi.mocked(api.measureDirectory).mockResolvedValue(100);
    await measureDirectory(p, rows(p)[0]);
    expect(rows(p)[p.cursor].name).toBe('b');
    expect(rows(p).map((item) => [item.name, item.size])).toEqual([
      ['b', 1],
      ['a', 100],
    ]);
  });
  it('stores the measured size and skips repeat measurements in the current list', async () => {
    const p = panel();
    const dir = entry('docs', { type: 'directory', size: 0 });
    p.entries = [dir];
    vi.mocked(api.measureDirectory).mockResolvedValue(1536);
    await measureDirectory(p, rows(p)[1]);
    await measureDirectory(p, rows(p)[1]);
    expect(api.measureDirectory).toHaveBeenCalledWith(
      dir.path,
      expect.any(String),
    );
    expect(api.measureDirectory).toHaveBeenCalledTimes(1);
    expect(p.entries[0].size).toBe(1536);
  });

  it('treats a measured empty directory as already calculated', async () => {
    const p = panel();
    p.entries = [entry('empty', { type: 'directory', size: 0 })];
    vi.mocked(api.measureDirectory).mockResolvedValue(0);
    await measureDirectory(p, rows(p)[1]);
    await measureDirectory(p, rows(p)[1]);
    expect(api.measureDirectory).toHaveBeenCalledTimes(1);
  });

  it('forgets measurements when the panel loads a different listing', async () => {
    const p = panel();
    p.entries = [entry('docs', { type: 'directory', size: 0 })];
    vi.mocked(api.measureDirectory).mockResolvedValue(1536);
    await measureDirectory(p, rows(p)[1]);

    vi.mocked(api.list)
      .mockResolvedValueOnce({
        path: '/other',
        parent: '/',
        entries: [entry('other', { path: '/other/other' })],
      })
      .mockResolvedValueOnce({
        path: '/home',
        parent: '/',
        entries: [entry('docs', { type: 'directory', size: 0 })],
      });
    await load(p, '/other');
    await load(p, '/home');
    await measureDirectory(p, rows(p)[1]);

    expect(api.measureDirectory).toHaveBeenCalledTimes(2);
  });

  it('skips files, the parent entry and concurrent runs', async () => {
    const p = panel();
    const dir = entry('docs', { type: 'directory', size: 0 });
    p.entries = [entry('a.txt'), dir];
    const deferred = (() => {
      let resolve!: (value: number) => void;
      const promise = new Promise<number>((yes) => (resolve = yes));
      return { promise, resolve };
    })();
    vi.mocked(api.measureDirectory).mockReturnValue(deferred.promise);
    const rowsList = rows(p);
    await measureDirectory(p, rowsList[2]);
    await measureDirectory(p, undefined);
    const pending = measureDirectory(p, rowsList[1]);
    const duplicate = measureDirectory(p, rowsList[1]);
    expect(api.measureDirectory).toHaveBeenCalledTimes(1);
    deferred.resolve(100);
    await pending;
    await duplicate;
    expect(p.entries[1].size).toBe(100);
  });

  it('marks the directory as sizing while measuring', async () => {
    const p = panel();
    p.entries = [entry('docs', { type: 'directory', size: 0 })];
    const deferred = (() => {
      let resolve!: (value: number) => void;
      const promise = new Promise<number>((yes) => (resolve = yes));
      return { promise, resolve };
    })();
    vi.mocked(api.measureDirectory).mockReturnValue(deferred.promise);
    const pending = measureDirectory(p, rows(p)[1]);
    expect(dirSizing.paths.includes(p.entries[0].path)).toBe(true);
    deferred.resolve(100);
    await pending;
    expect(dirSizing.paths.includes(p.entries[0].path)).toBe(false);
    expect(p.entries[0].size).toBe(100);
  });

  it('keeps <DIR> when measuring fails', async () => {
    const p = panel();
    p.entries = [entry('docs', { type: 'directory', size: 0 })];
    vi.mocked(api.measureDirectory).mockRejectedValue(new Error('denied'));
    await measureDirectory(p, rows(p)[1]);
    expect(p.entries[0].size).toBe(0);
  });
});

describe('asynchronous navigation', () => {
  it('shows partial listing warnings and clears them after a successful refresh', async () => {
    const p = panel();
    vi.mocked(api.list)
      .mockResolvedValueOnce({
        path: '/home',
        entries: [entry('valid')],
        skippedEntries: 1,
        warnings: [{ code: 'not_found', message: 'An entry disappeared' }],
      })
      .mockResolvedValueOnce({ path: '/home', entries: [entry('valid')] });
    await load(p);
    expect(p.entries).toHaveLength(1);
    expect(p.skippedEntries).toBe(1);
    expect(p.warnings?.[0].code).toBe('not_found');
    expect(p.error).toBeUndefined();
    await load(p);
    expect(p.skippedEntries).toBe(0);
    expect(p.warnings).toEqual([]);
  });

  it('ignores stale listing warnings after newer navigation completes', async () => {
    const old = deferred<Listing>();
    vi.mocked(api.list)
      .mockReturnValueOnce(old.promise)
      .mockResolvedValueOnce({ path: '/new', entries: [] });
    const p = panel();
    const pending = load(p, '/old');
    await load(p, '/new');
    old.resolve({
      path: '/old',
      entries: [],
      skippedEntries: 1,
      warnings: [{ code: 'not_found', message: 'stale' }],
    });
    await pending;
    expect(p.path).toBe('/new');
    expect(p.skippedEntries).toBe(0);
    expect(p.warnings).toEqual([]);
  });
  it('ignores an older successful response when navigation finishes out of order', async () => {
    const first = deferred<Listing>();
    const second = deferred<Listing>();
    vi.mocked(api.list)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const p = panel();
    const a = load(p, '/first');
    const b = load(p, '/second');
    second.resolve({ path: '/second', parent: '/', entries: [entry('new')] });
    await b;
    first.resolve({ path: '/first', entries: [entry('old')] });
    await a;
    expect(p.path).toBe('/second');
    expect(p.entries[0].name).toBe('new');
    expect(p.loading).toBe(false);
  });
  it('ignores an older error without clearing the current loading state', async () => {
    const first = deferred<Listing>();
    const second = deferred<Listing>();
    vi.mocked(api.list)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const p = panel();
    const a = load(p, '/first');
    const b = load(p, '/second');
    first.reject({ message: 'old error' });
    await a;
    expect(p.error).toBeUndefined();
    expect(p.loading).toBe(true);
    second.resolve({ path: '/second', entries: [] });
    await b;
    expect(p.loading).toBe(false);
  });
  it('keeps the current directory on error and permits recovery', async () => {
    const p = panel();
    p.entries = [entry('keep')];
    vi.mocked(api.list).mockRejectedValueOnce({ message: 'Permission denied' });
    await load(p, '/denied');
    expect(p.path).toBe('/home');
    expect(p.entries[0].name).toBe('keep');
    expect(p.error).toBe('Permission denied');
    vi.mocked(api.list).mockResolvedValueOnce({ path: '/ok', entries: [] });
    await load(p, '/ok');
    expect(p.error).toBeUndefined();
  });
  it('preserves surviving selections on refresh and focuses an operation result', async () => {
    const p = panel();
    p.entries = [entry('a'), entry('gone')];
    p.cursor = 1;
    p.selected = new Set(['/home/a', '/home/gone']);
    vi.mocked(api.list).mockResolvedValue({
      path: '/home',
      parent: '/',
      entries: [entry('a'), entry('new')],
    });
    await load(p);
    expect(p.selected).toEqual(new Set(['/home/a']));
    expect(rows(p)[p.cursor].name).toBe('a');
    await load(p, undefined, '/home/new');
    expect(rows(p)[p.cursor].name).toBe('new');
  });
  it('loads home initially and clears selections when changing directory', async () => {
    const p = panel();
    p.path = '';
    p.selected.add('/home/a');
    vi.mocked(api.list).mockResolvedValue({ path: '/other', entries: [] });
    await load(p);
    expect(api.list).toHaveBeenCalledWith('~');
    expect(p.selected.size).toBe(0);
    expect(p.cursor).toBe(0);
  });
  it('follows directory links and restores the child cursor on parent navigation', async () => {
    const p = panel();
    p.entries = [entry('link', { type: 'symlink', directoryTarget: true })];
    vi.mocked(api.list).mockResolvedValueOnce({
      path: '/linked',
      parent: '/',
      entries: [],
    });
    await open(p, rows(p)[1]);
    expect(api.list).toHaveBeenCalledWith('/home/link');
    expect(api.open).not.toHaveBeenCalled();
    vi.mocked(api.list).mockResolvedValueOnce({
      path: '/',
      entries: [
        entry('linked', {
          path: '/linked',
          type: 'directory',
          directoryTarget: true,
        }),
      ],
    });
    await open(p, rows(p)[0]);
    expect(rows(p)[p.cursor].path).toBe('/linked');
  });
  it('delegates file opening and displays errors without losing the listing', async () => {
    const p = panel();
    const file = entry('file');
    p.entries = [file];
    await open(p, undefined);
    p.loading = true;
    await open(p, file);
    expect(api.open).not.toHaveBeenCalled();
    p.loading = false;
    vi.mocked(api.open).mockRejectedValue({ message: 'No association' });
    await open(p, file);
    expect(api.open).toHaveBeenCalledWith('/home/file');
    expect(p.error).toBe('No association');
    expect(p.entries).toHaveLength(1);
  });
});
