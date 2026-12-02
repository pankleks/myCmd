// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from 'vitest';
import { modelThumbnail, resetModelThumbnails } from './modelThumbnail';
import { binaryStl, threeMf } from '../test/models';

const mocks = vi.hoisted(() => ({
  read: vi.fn(),
  read3mf: vi.fn(),
  picture: vi.fn(),
  created: vi.fn(),
  render: vi.fn(),
  setSize: vi.fn(),
  canvases: [] as HTMLCanvasElement[],
}));
vi.mock('../filesystem/api', () => ({
  api: {
    readStlPreview: mocks.read,
    read3mfPreview: mocks.read3mf,
    read3mfThumbnail: mocks.picture,
  },
}));
// jsdom has no WebGL: keep real three.js geometry, fake only the renderer.
vi.mock('three', async (importOriginal) => ({
  ...(await importOriginal<typeof import('three')>()),
  WebGLRenderer: class {
    domElement = document.createElement('canvas');
    constructor(options: unknown) {
      mocks.created(options);
      this.domElement.toDataURL = () => 'data:image/png;base64,model';
      mocks.canvases.push(this.domElement);
    }
    setPixelRatio() {}
    setClearColor() {}
    setSize = mocks.setSize;
    render = mocks.render;
    dispose() {}
  },
}));

beforeEach(() => {
  vi.resetAllMocks();
  mocks.canvases.length = 0;
  resetModelThumbnails();
  mocks.read.mockResolvedValue(binaryStl());
});

it('draws every model with one shared transparent renderer', async () => {
  const signal = new AbortController().signal;
  await expect(modelThumbnail('/a.stl', 'stl', 320, signal)).resolves.toBe(
    'data:image/png;base64,model',
  );
  await modelThumbnail('/b.stl', 'stl', 320, signal);
  expect(mocks.created).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ alpha: true }),
  );
  expect(mocks.setSize).toHaveBeenCalledWith(320, 320, false);
  expect(mocks.render).toHaveBeenCalledTimes(2);
  expect(mocks.read.mock.calls).toEqual([['/a.stl'], ['/b.stl']]);
});

it('builds a new renderer after the WebView takes the context back', async () => {
  const signal = new AbortController().signal;
  await modelThumbnail('/a.stl', 'stl', 320, signal);
  mocks.canvases[0].dispatchEvent(new Event('webglcontextlost'));
  await modelThumbnail('/b.stl', 'stl', 320, signal);
  expect(mocks.created).toHaveBeenCalledTimes(2);
});

it('reports a missing WebGL once and does not try again', async () => {
  mocks.created.mockImplementation(() => {
    throw new Error('Error creating WebGL context.');
  });
  const signal = new AbortController().signal;
  for (const path of ['/a.stl', '/b.stl'])
    await expect(modelThumbnail(path, 'stl', 320, signal)).rejects.toThrow(
      'WebGL is not available',
    );
  expect(mocks.created).toHaveBeenCalledOnce();
});

it('stops before drawing when the tile scrolled away, and rejects empty models', async () => {
  const controller = new AbortController();
  controller.abort(new Error('scrolled away'));
  await expect(
    modelThumbnail('/a.stl', 'stl', 320, controller.signal),
  ).rejects.toThrow('scrolled away');
  expect(mocks.render).not.toHaveBeenCalled();
  mocks.read.mockResolvedValue(binaryStl(0));
  await expect(
    modelThumbnail('/empty.stl', 'stl', 320, new AbortController().signal),
  ).rejects.toThrow('no triangles');
});

it('uses the picture saved in a 3MF model without reading the model', async () => {
  mocks.picture.mockResolvedValue('data:image/png;base64,saved');
  await expect(
    modelThumbnail('/plate.3mf', '3mf', 320, new AbortController().signal),
  ).resolves.toBe('data:image/png;base64,saved');
  expect(mocks.picture).toHaveBeenCalledWith('/plate.3mf', 320);
  expect(mocks.read3mf).not.toHaveBeenCalled();
  expect(mocks.created).not.toHaveBeenCalled();
});

it('draws a 3MF model that has no saved picture', async () => {
  mocks.picture.mockRejectedValue({ code: 'no_thumbnail' });
  mocks.read3mf.mockResolvedValue(threeMf());
  await expect(
    modelThumbnail('/plate.3mf', '3mf', 320, new AbortController().signal),
  ).resolves.toBe('data:image/png;base64,model');
  expect(mocks.read3mf).toHaveBeenCalledWith('/plate.3mf');
  expect(mocks.render).toHaveBeenCalledOnce();
});
