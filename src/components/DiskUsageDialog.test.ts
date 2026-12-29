// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { listen } from '@tauri-apps/api/event';
import DiskUsageDialog from './DiskUsageDialog.svelte';
import { api } from '../filesystem/api';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
vi.mock('../filesystem/api', () => ({
  api: {
    diskSpace: vi.fn(),
    analyzeDisk: vi.fn(),
    cancelDirectorySizing: vi.fn(),
  },
  errorMessage: (error: Error) => error.message,
}));

const GB = 1024 ** 3;
const video = { path: '/home/me/video.mkv', parent: '/home/me', size: 40 * GB };
const file = { path: '/home/me/disk.img', parent: '/home/me', size: 9 * GB };
const folder = { path: '/home/me/videos', parent: '/home/me', size: 50 * GB };
const show = vi.fn();
const showAll = vi.fn();
const unlisten = vi.fn();
let component: ReturnType<typeof mount> | undefined;
let target: HTMLDivElement;

function open() {
  component = mount(DiskUsageDialog, {
    target,
    props: {
      roots: [
        { name: 'Home', path: '/home/me', type: 'home' },
        { name: '/', path: '/', type: 'root' },
        { name: '/mnt/nas', path: '/mnt/nas', type: 'mount' },
        { name: '/run/gvfs', path: '/run/gvfs', type: 'mount' },
      ],
      onshow: show,
      onshowall: showAll,
      onclose: vi.fn(),
    },
  });
  flushSync();
}
async function close() {
  if (component) await unmount(component);
  component = undefined;
}
function button(label: string) {
  return [...target.querySelectorAll('button')].find(
    (button) =>
      button.getAttribute('aria-label') === label ||
      button.textContent?.trim() === label,
  )!;
}
const items = () => [
  ...target.querySelectorAll<HTMLButtonElement>('.items button'),
];
async function shows(text: string) {
  await vi.waitFor(() => {
    flushSync();
    expect(target.textContent?.replace(/\s+/g, ' ')).toContain(text);
  });
}

beforeEach(() => {
  vi.resetAllMocks();
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', {
    value: vi.fn(),
    configurable: true,
  });
  vi.mocked(listen).mockResolvedValue(unlisten);
  vi.mocked(api.cancelDirectorySizing).mockResolvedValue(undefined);
  vi.mocked(api.diskSpace).mockImplementation(async (path) => {
    if (path === '/mnt/nas') throw new Error('Host is down');
    return path === '/'
      ? { total: 200 * GB, used: 150 * GB, available: 40 * GB }
      : { total: 0, used: 0, available: 0 };
  });
  target = document.createElement('div');
  document.body.append(target);
});
afterEach(async () => {
  await close();
  target.remove();
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
});

// First: the last analysis is kept for the next dialog.
it('stops an analysis with Stop or by closing, without an error', async () => {
  let reject!: (cause: unknown) => void;
  vi.mocked(api.analyzeDisk).mockImplementation(
    () => new Promise((_, fail) => (reject = fail)),
  );
  open();
  button('Analyze /').click();
  await vi.waitFor(() => expect(api.analyzeDisk).toHaveBeenCalledOnce());
  const id = vi.mocked(api.analyzeDisk).mock.calls[0][1];
  const report = vi.mocked(listen).mock.calls[0][1] as (event: unknown) => void;
  report({ payload: { requestId: 'other', files: 9, size: 9 } });
  report({ payload: { requestId: id, files: 3, size: 2 * GB } });
  await shows('3 files · 2.0 GB of 150.0 GB used');
  button('Stop').click();
  expect(api.cancelDirectorySizing).toHaveBeenLastCalledWith([id]);
  reject({ code: 'cancelled', message: 'cancelled' });
  await vi.waitFor(() => {
    flushSync();
    expect(button('Analyze /').disabled).toBe(false);
  });
  expect(target.querySelector('[role="alert"]')).toBeNull();
  expect(unlisten).toHaveBeenCalledOnce();

  button('Analyze /').click();
  await vi.waitFor(() => expect(api.analyzeDisk).toHaveBeenCalledTimes(2));
  await close();
  expect(api.cancelDirectorySizing).toHaveBeenLastCalledWith([
    vi.mocked(api.analyzeDisk).mock.calls[1][1],
  ]);
});

it('shows the space of real disks and a failed analysis', async () => {
  vi.mocked(api.analyzeDisk).mockRejectedValue(new Error('Cannot read disk'));
  open();
  await shows('150.0 GB (75%) 200.0 GB 40.0 GB');
  await shows('/mnt/nasNot available');
  expect(button('Analyze /home/me')).toBeUndefined();
  expect(button('Analyze /run/gvfs')).toBeUndefined();
  button('Analyze /').click();
  await vi.waitFor(() => {
    flushSync();
    expect(target.querySelector('[role="alert"]')?.textContent).toBe(
      'Cannot read disk',
    );
  });
});

it('lists the largest items, shows a chosen one, and keeps the list', async () => {
  vi.mocked(api.analyzeDisk).mockResolvedValue({
    folders: [folder, { ...folder, path: '/home/me/music', size: GB }],
    files: [video, file],
    size: 100 * GB,
    skipped: 2,
  });
  open();
  button('Analyze /').click();
  await shows('100.0 GB in files of 150.0 GB used. 2 items could not be read');
  expect(items().map((row) => row.title)).toEqual([
    '/home/me/videos',
    '/home/me/music',
  ]);
  await vi.waitFor(() => expect(document.activeElement).toBe(items()[0]));
  items()[0].dispatchEvent(
    new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }),
  );
  expect(document.activeElement).toBe(items()[1]);

  await close();
  open();
  expect(document.activeElement).toBe(items()[0]);
  button('Open in panel').click();
  expect(showAll).toHaveBeenLastCalledWith('/', 'folders', [
    folder,
    expect.objectContaining({ path: '/home/me/music' }),
  ]);
  button('Files').click();
  flushSync();
  button('Open in panel').click();
  expect(showAll).toHaveBeenLastCalledWith('/', 'files', [video, file]);
  items()[0].click();
  expect(show).toHaveBeenCalledExactlyOnceWith(video);
  expect(api.analyzeDisk).toHaveBeenCalledOnce();
});
