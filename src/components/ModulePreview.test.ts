// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import ModulePreview from './ModulePreview.svelte';
import FilePreview from './FilePreview.svelte';
import { protrackerModule } from '../test/modules';
import type { ModulePlayerEvents } from '../utils/modulePlayer';

const mocks = vi.hoisted(() => ({
  read: vi.fn(),
  text: vi.fn(),
  editor: vi.fn(),
  create: vi.fn(),
  play: vi.fn(),
  pause: vi.fn(),
  seek: vi.fn(),
  setVolume: vi.fn(),
  dispose: vi.fn(),
}));
vi.mock('../filesystem/api', () => ({
  api: { readModulePreview: mocks.read, readTextPreview: mocks.text },
  errorMessage: (error: Error) => error.message,
}));
vi.mock('../monaco', () => ({ createViewerEditor: mocks.editor }));
// Real libopenmpt reads the song; only the Web Audio player is fake.
vi.mock('../utils/trackerModule', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../utils/trackerModule')>()),
  loadLibopenmpt: (await import('../test/modules')).libopenmpt,
}));
vi.mock('../utils/modulePlayer', () => ({ createModulePlayer: mocks.create }));

let target: HTMLDivElement;
let component: ReturnType<typeof mount> | undefined;
let onerror = vi.fn<(message: string) => void>();
let events: ModulePlayerEvents;

function mountPreview(props: { autoplay?: boolean; data?: ArrayBuffer } = {}) {
  component = mount(ModulePreview, {
    target,
    props: {
      name: 'song.mod',
      data: props.data ?? protrackerModule(),
      autoplay: props.autoplay ?? false,
      autofocus: true,
      onerror,
    },
  });
  flushSync();
}

async function ready() {
  await vi.waitFor(() => {
    flushSync();
    expect(target.querySelector('.viewer-loading')).toBeNull();
  });
}

const button = () => target.querySelector<HTMLButtonElement>('.module-play')!;

beforeEach(() => {
  vi.resetAllMocks();
  // jsdom has no layout or canvas; the meters have their own tests.
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
  mocks.create.mockImplementation(
    async (
      _data: ArrayBuffer,
      _volume: number,
      handlers: ModulePlayerEvents,
    ) => {
      events = handlers;
      return {
        play: mocks.play,
        pause: mocks.pause,
        seek: mocks.seek,
        setVolume: mocks.setVolume,
        dispose: mocks.dispose,
      };
    },
  );
  target = document.createElement('div');
  document.body.append(target);
  onerror = vi.fn();
});
afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  target.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it('shows the song information and sample names', async () => {
  mountPreview();
  await ready();
  expect(onerror).not.toHaveBeenCalled();
  expect(target.querySelector('h3')!.textContent).toBe('test song');
  const details = target.querySelector('dl')!.textContent!;
  expect(details).toContain('ProTracker MOD (M.K.)');
  expect(details).toContain('0:07');
  expect(details).toContain('4 channels, 1 pattern');
  const samples = [...target.querySelectorAll('.module-names li')].map(
    (item) => item.textContent,
  );
  expect(samples).toEqual(['01square wave', '02', '03greetings!']);
  expect(target.textContent).not.toContain('Instruments');
  expect(target.querySelector('.module-time')!.textContent).toBe('0:00 / 0:07');
});

it('waits for Play without autoplay, then toggles playback', async () => {
  mountPreview();
  await ready();
  expect(mocks.play).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(button());
  button().click();
  flushSync();
  expect(mocks.play).toHaveBeenCalledOnce();
  expect(button().textContent).toBe('Pause');
  button().click();
  flushSync();
  expect(mocks.pause).toHaveBeenCalledOnce();
  expect(button().textContent).toBe('Play');
});

it('plays at once with autoplay and follows the position', async () => {
  mountPreview({ autoplay: true });
  await ready();
  expect(mocks.play).toHaveBeenCalledOnce();
  events.onposition({ seconds: 3.5, order: 0, pattern: 0, row: 29 });
  flushSync();
  expect(target.querySelector('.module-time')!.textContent).toBe('0:03 / 0:07');
  expect(target.querySelector('.module-position')!.textContent).toContain(
    'Order 1 of 1 · Pattern 0 · Row 29',
  );
  events.onend();
  flushSync();
  expect(button().textContent).toBe('Play');
});

it('shows channel meters that follow the player levels', async () => {
  const frames = vi.spyOn(window, 'requestAnimationFrame');
  mountPreview({ autoplay: true });
  await ready();
  expect(target.querySelector('canvas.module-meters')).not.toBeNull();
  events.onlevels!(
    new Float32Array([1, 0, 0, 0]),
    new Uint8Array([1, 0, 0, 0]),
  );
  expect(frames).toHaveBeenCalled();
});

it('seeks and changes the volume', async () => {
  mountPreview();
  await ready();
  const seek = target.querySelector<HTMLInputElement>(
    'input[aria-label="Position"]',
  )!;
  const volume = target.querySelector<HTMLInputElement>(
    'input[aria-label="Volume"]',
  )!;
  seek.value = '5';
  seek.dispatchEvent(new Event('input', { bubbles: true }));
  expect(mocks.seek).toHaveBeenCalledWith(5);
  volume.value = '0.5';
  volume.dispatchEvent(new Event('input', { bubbles: true }));
  expect(mocks.setVolume).toHaveBeenCalledWith(0.5);
});

it('stops the player when the preview closes', async () => {
  mountPreview({ autoplay: true });
  await ready();
  await unmount(component!);
  component = undefined;
  expect(mocks.dispose).toHaveBeenCalledOnce();
});

it('shows the song without playback when audio is not available', async () => {
  mocks.create.mockRejectedValue(new Error('this window cannot play audio'));
  mountPreview({ autoplay: true });
  await ready();
  expect(target.querySelector('h3')!.textContent).toBe('test song');
  expect(target.querySelector('.module-notice')!.textContent).toBe(
    'Playback is not available: this window cannot play audio.',
  );
  expect(button().disabled).toBe(true);
});

it('reports files libopenmpt cannot read', async () => {
  mountPreview({ data: new ArrayBuffer(64) });
  await vi.waitFor(() =>
    expect(onerror).toHaveBeenCalledWith(
      'Cannot play module: This file is not a module libopenmpt can play',
    ),
  );
  expect(mocks.create).not.toHaveBeenCalled();
});

function mountFile(name: string) {
  component = mount(FilePreview, {
    target,
    props: {
      path: `/${name}`,
      name,
      extension: name.split('.').pop()!,
      autoplay: true,
    },
  });
  flushSync();
}

it('plays modules in the file viewer without text search', async () => {
  mocks.read.mockResolvedValue(protrackerModule());
  mountFile('song.MOD');
  await vi.waitFor(() => {
    flushSync();
    expect(mocks.play).toHaveBeenCalled();
  });
  expect(mocks.read).toHaveBeenCalledWith('/song.MOD');
  expect(target.querySelector('h2')!.textContent).toBe('Preview');
  expect(target.textContent).not.toContain('Search');
});

it('shows text files with module extensions, such as go.mod, as text', async () => {
  mocks.read.mockRejectedValue({
    code: 'not_a_module',
    message: 'This file is not a tracker module',
  });
  mocks.text.mockResolvedValue('module example.com/app\n');
  mocks.editor.mockReturnValue({ dispose: vi.fn(), focus: vi.fn() });
  mountFile('go.mod');
  await vi.waitFor(() => expect(mocks.editor).toHaveBeenCalled());
  expect(mocks.editor.mock.calls[0][1]).toBe('module example.com/app\n');
  flushSync();
  expect(target.querySelector('.module-preview')).toBeNull();
  expect(target.textContent).toContain('Search');
  expect(target.querySelector('[role="alert"]')).toBeNull();
});
