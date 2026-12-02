// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import ModelPreview from './ModelPreview.svelte';
import FilePreview from './FilePreview.svelte';
import { binaryStl, threeMf } from '../test/models';

const mocks = vi.hoisted(() => ({
  read: vi.fn(),
  read3mf: vi.fn(),
  picture: vi.fn(),
  render: vi.fn(),
  dispose: vi.fn(),
  contextLoss: vi.fn(),
  webgl: vi.fn(),
}));
vi.mock('../filesystem/api', () => ({
  api: {
    readStlPreview: mocks.read,
    read3mfPreview: mocks.read3mf,
    read3mfPicture: mocks.picture,
  },
  errorMessage: (error: Error) => error.message,
}));
// jsdom has no WebGL: keep real three.js geometry, fake only the renderer.
vi.mock('three', async (importOriginal) => ({
  ...(await importOriginal<typeof import('three')>()),
  WebGLRenderer: class {
    domElement = document.createElement('canvas');
    constructor() {
      mocks.webgl();
    }
    setPixelRatio() {}
    setClearColor() {}
    setSize() {}
    render = mocks.render;
    dispose = mocks.dispose;
    forceContextLoss = mocks.contextLoss;
  },
}));

let target: HTMLDivElement;
let component: ReturnType<typeof mount> | undefined;
let onerror = vi.fn<(message: string) => void>();

function mountPreview(format: 'stl' | '3mf' = 'stl') {
  component = mount(ModelPreview, {
    target,
    props: {
      path: `/model.${format}`,
      name: `model.${format}`,
      format,
      autofocus: true,
      onerror,
    },
  });
  flushSync();
}

beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(640);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(480);
  mocks.read.mockResolvedValue(binaryStl());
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

async function loaded() {
  await vi.waitFor(() => {
    flushSync();
    expect(target.querySelector('.viewer-loading')).toBeNull();
  });
}

it('renders the model with its size and triangle count, then frees WebGL on close', async () => {
  mountPreview();
  await loaded();
  expect(onerror).not.toHaveBeenCalled();
  expect(target.querySelector('.model-canvas canvas')).not.toBeNull();
  expect(mocks.render).toHaveBeenCalled();
  expect(document.activeElement).toBe(target.querySelector('.model-canvas'));
  const toolbar = target.querySelector('.model-toolbar')!.textContent!;
  expect(toolbar).toContain('10 × 20 × 30');
  expect(toolbar).toContain('1 triangle');
  await unmount(component!);
  component = undefined;
  expect(mocks.dispose).toHaveBeenCalled();
  expect(mocks.contextLoss).toHaveBeenCalled();
});

it('shows 3MF models with every build item', async () => {
  mocks.read3mf.mockResolvedValue(threeMf());
  mountPreview('3mf');
  await loaded();
  expect(onerror).not.toHaveBeenCalled();
  expect(mocks.read).not.toHaveBeenCalled();
  expect(mocks.read3mf).toHaveBeenCalledWith('/model.3mf');
  const toolbar = target.querySelector('.model-toolbar')!.textContent!;
  expect(toolbar).toContain('10 × 20 × 30');
  expect(toolbar).toContain('2 triangles');
});

it('shows the picture saved in a 3MF model that is too large to draw', async () => {
  mocks.read3mf.mockRejectedValue({
    code: 'file_too_large',
    message: '3MF models larger than 128 MiB cannot be previewed',
  });
  mocks.picture.mockResolvedValue('data:image/png;base64,cover');
  mountPreview('3mf');
  await loaded();
  expect(onerror).not.toHaveBeenCalled();
  expect(target.querySelector('img')!.getAttribute('src')).toBe(
    'data:image/png;base64,cover',
  );
  expect(target.querySelector('.model-notice')!.textContent).toBe(
    '3MF models larger than 128 MiB cannot be previewed. Showing the picture saved in the file.',
  );
  expect(target.querySelector<HTMLElement>('.model-canvas')!.hidden).toBe(true);
  const buttons = target.querySelectorAll<HTMLButtonElement>(
    '.model-toolbar button',
  );
  expect([...buttons].every((button) => button.disabled)).toBe(true);
  expect(mocks.webgl).not.toHaveBeenCalled();
});

it('reports the original error when a 3MF model has no usable picture', async () => {
  mocks.read3mf.mockRejectedValue(new Error('Too big'));
  mocks.picture.mockRejectedValue({ code: 'no_thumbnail' });
  mountPreview('3mf');
  await vi.waitFor(() =>
    expect(onerror).toHaveBeenCalledWith('Cannot preview model: Too big'),
  );
  expect(target.querySelector('img')).toBeNull();
});

it('toggles wireframe and redraws', async () => {
  mountPreview();
  await loaded();
  const button = Array.from(target.querySelectorAll('button')).find(
    (button) => button.textContent === 'Wireframe',
  )!;
  const renders = mocks.render.mock.calls.length;
  button.click();
  flushSync();
  expect(button.getAttribute('aria-pressed')).toBe('true');
  expect(mocks.render.mock.calls.length).toBeGreaterThan(renders);
});

it('leaves arrow keys to the gallery instead of panning the model', async () => {
  mountPreview();
  await loaded();
  const event = new KeyboardEvent('keydown', {
    key: 'ArrowRight',
    bubbles: true,
    cancelable: true,
  });
  target.querySelector('.model-canvas')!.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
});

it('reports a missing WebGL context', async () => {
  mocks.webgl.mockImplementation(() => {
    throw new Error('Error creating WebGL context.');
  });
  mountPreview();
  await vi.waitFor(() => expect(onerror).toHaveBeenCalled());
  expect(onerror.mock.calls[0][0]).toContain('WebGL is not available');
});

it('reports read failures', async () => {
  mocks.read.mockRejectedValue(new Error('This file is not an STL model'));
  mountPreview();
  await vi.waitFor(() =>
    expect(onerror).toHaveBeenCalledWith(
      'Cannot preview model: This file is not an STL model',
    ),
  );
});

it('places model controls in the shared header without text search', async () => {
  component = mount(FilePreview, {
    target,
    props: { path: '/model.stl', name: 'model.stl', extension: 'STL' },
  });
  flushSync();
  await vi.waitFor(() => {
    flushSync();
    expect(
      target.querySelector('.viewer-header .model-toolbar'),
    ).not.toBeNull();
  });
  expect(
    target.querySelector('.viewer-editor-shell .model-toolbar'),
  ).toBeNull();
  expect(target.querySelector('h2')!.textContent).toBe('Preview');
  expect(target.textContent).not.toContain('Search');
});
