// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import OperationDialog, { type Action } from './OperationDialog.svelte';
import type { FileEntry } from '../filesystem/types';
import { preferences } from '../state/preferences.svelte';

vi.mock('../filesystem/api', () => ({ api: { saveConfig: vi.fn() } }));

let component: ReturnType<typeof mount>;
let target: HTMLDivElement;
const submit = vi.fn();
const close = vi.fn();

function entry(name: string, type: FileEntry['type'] = 'directory'): FileEntry {
  return {
    name,
    path: `/source/${name}`,
    type,
    extension: '',
    size: 0,
    hidden: false,
    directoryTarget: type === 'directory',
  };
}

function show(
  entries: FileEntry[],
  action: Action = 'compress',
  permanent = false,
) {
  component = mount(OperationDialog, {
    target,
    props: {
      action,
      entries,
      parent: '/source',
      destination: '/target',
      permanent,
      onsubmit: submit,
      onclose: close,
    },
  });
  flushSync();
}

beforeEach(() => {
  preferences.compressionLevel = 6;
  vi.clearAllMocks();
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', {
    value: vi.fn(),
    configurable: true,
  });
  target = document.createElement('div');
  document.body.append(target);
});

afterEach(async () => {
  if (component) await unmount(component);
  target.remove();
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
});

it.each([
  [[entry('My folder')], 'My folder.zip'],
  [[entry('notes.txt', 'file')], 'notes.txt.zip'],
  [[entry('One'), entry('Two')], 'Archive.zip'],
])('defaults the ZIP name for %j to %s', async (entries, name) => {
  show(entries as FileEntry[]);
  const inputs = target.querySelectorAll('input');
  expect(inputs[0].value).toBe(name);
  expect(inputs[1].value).toBe('/target');
  await tick();
  expect(inputs[0].selectionEnd).toBe(name.length);
  target.querySelector<HTMLButtonElement>('[type="submit"]')!.click();
  expect(submit).toHaveBeenCalledExactlyOnceWith({
    type: 'compress',
    sources: (entries as FileEntry[]).map((e) => e.path),
    destination: '/target',
    name,
    compressionLevel: 6,
  });
});

it('submits an edited name and destination', () => {
  show([entry('Folder')]);
  const inputs = target.querySelectorAll('input');
  for (const [index, value] of ['Backup.zip', '/another target'].entries()) {
    inputs[index].value = value;
    inputs[index].dispatchEvent(new Event('input', { bubbles: true }));
  }
  target.querySelector<HTMLButtonElement>('[type="submit"]')!.click();
  expect(submit).toHaveBeenCalledExactlyOnceWith({
    type: 'compress',
    sources: ['/source/Folder'],
    destination: '/another target',
    name: 'Backup.zip',
    compressionLevel: 6,
  });
});

it('cancels without starting compression', () => {
  show([entry('Folder')]);
  target
    .querySelector('dialog')!
    .dispatchEvent(new Event('cancel', { cancelable: true }));
  expect(close).toHaveBeenCalledOnce();
  expect(submit).not.toHaveBeenCalled();
});

it.each([
  ['1', 1],
  ['6', 6],
  ['9', 9],
])(
  'uses and remembers compression level %s on submission',
  async (value, level) => {
    show([entry('Folder')]);
    const select = target.querySelector('select')!;
    expect(select.value).toBe('6');
    select.value = value;
    select.dispatchEvent(new Event('change', { bubbles: true }));
    expect(preferences.compressionLevel).toBe(6);
    target.querySelector<HTMLButtonElement>('[type="submit"]')!.click();
    expect(submit).toHaveBeenCalledWith(
      expect.objectContaining({ compressionLevel: level }),
    );
    expect(preferences.compressionLevel).toBe(level);
    await unmount(component);
    show([entry('Another folder')]);
    expect(target.querySelector('select')!.value).toBe(value);
  },
);

it('does not remember a compression change when the dialog is cancelled', () => {
  preferences.compressionLevel = 1;
  show([entry('Folder')]);
  const select = target.querySelector('select')!;
  expect(select.value).toBe('1');
  select.value = '9';
  select.dispatchEvent(new Event('change', { bubbles: true }));
  target.querySelector<HTMLButtonElement>('[type="button"]')!.click();
  expect(close).toHaveBeenCalledOnce();
  expect(submit).not.toHaveBeenCalled();
  expect(preferences.compressionLevel).toBe(1);
});

it('names the items a delete will remove', () => {
  const entries = Array.from({ length: 12 }, (_, i) => entry(`item${i}`));
  show(entries, 'delete');
  const names = [...target.querySelectorAll('.delete-names li')].map((li) =>
    li.textContent?.trim(),
  );
  expect(names).toEqual([
    ...entries.slice(0, 10).map((e) => e.name),
    '…and 2 more',
  ]);
  expect(target.querySelector('p')!.textContent).toMatch(
    /Move\s+12 items\s+to the (Recycle Bin|Trash)\?/,
  );
});

it('keeps the existing copy dialog unchanged', () => {
  show([entry('Folder')], 'copy');
  expect(target.querySelector('select')).toBeNull();
  expect(target.querySelectorAll('input')).toHaveLength(1);
  expect(target.querySelector('input')!.value).toBe('/target');
  target.querySelector<HTMLButtonElement>('[type="submit"]')!.click();
  expect(submit).toHaveBeenCalledExactlyOnceWith({
    type: 'copy',
    sources: ['/source/Folder'],
    destination: '/target',
  });
});

it('selects only the base name when renaming a file', async () => {
  show([entry('notes.tar.gz', 'file')], 'rename');
  await tick();
  const input = target.querySelector('input')!;
  expect([input.selectionStart, input.selectionEnd]).toEqual([0, 9]);
});

it.each([
  [false, true],
  [true, false],
])(
  'focuses the confirm button for delete (permanent: %s): %s',
  async (permanent, focused) => {
    show([entry('Old')], 'delete', permanent);
    await tick();
    const confirm = target.querySelector('[type="submit"]');
    expect(document.activeElement === confirm).toBe(focused);
  },
);
