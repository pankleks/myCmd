// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import FilePanel from './FilePanel.svelte';
import { commander, createPanel } from '../state/commander.svelte';
import { api } from '../filesystem/api';
import { preferences } from '../state/preferences.svelte';
import { locationKey } from '../filesystem/providers';

vi.mock('../filesystem/api', () => ({
  api: { listSftp: vi.fn(), startFileDrag: vi.fn() },
  errorMessage: String,
}));
let component: ReturnType<typeof mount>;
let target: HTMLDivElement;
const oncontext = vi.fn();
const onconnections = vi.fn();
beforeEach(async () => {
  vi.clearAllMocks();
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
  commander.left = createPanel();
  commander.right = createPanel();
  commander.activePanel = 'right';
  commander.left.path = '/left';
  commander.left.entries = ['a.txt', 'b.txt'].map((name) => ({
    name,
    path: `/left/${name}`,
    type: 'file',
    size: 0,
    extension: 'txt',
    hidden: false,
    directoryTarget: false,
  }));
  target = document.createElement('div');
  document.body.append(target);
  component = mount(FilePanel, {
    target,
    props: {
      panel: commander.left,
      side: 'left',
      roots: [],
      oncontext,
      onconnections,
    },
  });
  flushSync();
  await tick();
});
afterEach(async () => {
  await unmount(component);
  target.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
function rightClick(selector: string) {
  target.querySelector(selector)!.dispatchEvent(
    new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: 45,
      clientY: 80,
    }),
  );
  flushSync();
}

it('requests reconnection to the saved folder when a remote favorite is disconnected', async () => {
  const path = locationKey({
    kind: 'sftp',
    connectionId: 'work',
    path: '/saved',
  });
  preferences.pinnedDirectories = [path];
  vi.mocked(api.listSftp).mockRejectedValue({
    code: 'sftp_disconnected',
    message: 'Disconnected',
  });
  target.querySelector('input')!.focus();
  flushSync();
  Array.from(target.querySelectorAll<HTMLButtonElement>('.location-option'))
    .find((button) => button.textContent?.includes('/saved'))!
    .click();
  await vi.waitFor(() =>
    expect(onconnections).toHaveBeenCalledWith('left', path),
  );
  expect(commander.left.path).toBe('/left');
  expect(commander.left.error).toBeUndefined();
  preferences.pinnedDirectories = [];
});
it('preserves selected items and activates the clicked panel', () => {
  commander.left.selected = new Set(['/left/a.txt', '/left/b.txt']);
  rightClick('#left-1 .filename');
  expect(commander.activePanel).toBe('left');
  expect(commander.left.cursor).toBe(1);
  expect([...commander.left.selected]).toEqual(['/left/a.txt', '/left/b.txt']);
  expect(oncontext).toHaveBeenCalledWith('left', 45, 80, true);
});

it('clears the previous selection when right-clicking another item', () => {
  commander.left.selected = new Set(['/left/a.txt']);
  rightClick('#left-1');
  expect(commander.left.selected.size).toBe(0);
  expect(commander.left.cursor).toBe(1);
});

it('requests the empty-space menu without an item', () => {
  rightClick('#list-left');
  expect(oncontext).toHaveBeenCalledWith('left', 45, 80, false);
});

it.each([{ key: 'F10', shiftKey: true }, { key: 'ContextMenu' }])(
  'opens at the focused item with keyboard: %j',
  (options) => {
    const list = target.querySelector<HTMLElement>('#list-left')!;
    list.focus();
    const event = new KeyboardEvent('keydown', {
      ...options,
      bubbles: true,
      cancelable: true,
    });
    list.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(oncontext).toHaveBeenCalledWith('left', 24, 0, true);
  },
);

it('says the folder is empty even with a parent row', () => {
  const [entry] = commander.left.entries;
  expect(target.querySelector('.empty')).toBeNull();
  commander.left.parent = '/';
  commander.left.entries = [];
  flushSync();
  expect(target.querySelector('.empty')?.textContent?.trim()).toBe(
    'This folder is empty',
  );
  const hidden = { ...entry, name: '.env', path: '/left/.env', hidden: true };
  commander.left.entries = [hidden];
  flushSync();
  expect(target.querySelector('.empty')?.textContent).toContain(
    'only hidden files',
  );
});

function dragRow(index: number, distance: number) {
  const row = target.querySelector(`[data-index="${index}"]`)!;
  row.dispatchEvent(
    new MouseEvent('mousedown', {
      bubbles: true,
      button: 0,
      clientX: 10,
      clientY: 10,
    }),
  );
  window.dispatchEvent(
    new MouseEvent('mousemove', {
      buttons: 1,
      clientX: 10 + distance,
      clientY: 10,
    }),
  );
  row.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  flushSync();
}

it('drags the selected items out without changing the selection', () => {
  vi.mocked(api.startFileDrag).mockResolvedValue();
  commander.left.selected = new Set(['/left/a.txt', '/left/b.txt']);
  flushSync();
  dragRow(1, 10);
  expect(api.startFileDrag).toHaveBeenCalledWith([
    '/left/a.txt',
    '/left/b.txt',
  ]);
  expect([...commander.left.selected]).toEqual(['/left/a.txt', '/left/b.txt']);
  expect(commander.left.cursor).toBe(1);
  expect(commander.activePanel).toBe('left');
});

it('drags only an unselected row, and not before the mouse moves', () => {
  vi.mocked(api.startFileDrag).mockResolvedValue();
  commander.left.selected = new Set(['/left/a.txt']);
  flushSync();
  dragRow(1, 2);
  expect(api.startFileDrag).not.toHaveBeenCalled();
  dragRow(1, 10);
  expect(api.startFileDrag).toHaveBeenCalledWith(['/left/b.txt']);
});
