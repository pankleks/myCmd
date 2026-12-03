import { beforeEach, expect, it, vi } from 'vitest';

const audio = vi.hoisted(() => ({
  contexts: [] as FakeContext[],
  nodes: [] as FakeNode[],
  addModule: vi.fn(),
}));

class FakeParam {
  value = 1;
}
class FakeGain {
  gain = new FakeParam();
  connect = vi.fn((target: unknown) => target);
  disconnect = vi.fn();
}
class FakeContext {
  destination = {};
  audioWorklet = { addModule: audio.addModule };
  resume = vi.fn(async () => {});
  suspend = vi.fn(async () => {});
  close = vi.fn(async () => {});
  gains: FakeGain[] = [];
  constructor() {
    audio.contexts.push(this);
  }
  createGain() {
    const gain = new FakeGain();
    this.gains.push(gain);
    return gain;
  }
}
class FakeNode {
  port = {
    postMessage: vi.fn(),
    onmessage: null as ((event: { data: unknown }) => void) | null,
  };
  onprocessorerror: (() => void) | null = null;
  connect = vi.fn((target: unknown) => target);
  disconnect = vi.fn();
  constructor(
    readonly context: FakeContext,
    readonly name: string,
    readonly options: AudioWorkletNodeOptions,
  ) {
    audio.nodes.push(this);
  }
}

const events = () => ({
  onposition: vi.fn(),
  onend: vi.fn(),
  onerror: vi.fn(),
  onlevels: vi.fn(),
});

// Each test gets a fresh module, so the shared audio context starts over.
async function player() {
  return (await import('./modulePlayer')).createModulePlayer;
}

beforeEach(() => {
  vi.resetModules();
  vi.resetAllMocks();
  audio.contexts.length = audio.nodes.length = 0;
  vi.stubGlobal('AudioContext', FakeContext);
  vi.stubGlobal('AudioWorkletNode', FakeNode);
});

it('shares one audio context and gives each module its own node', async () => {
  const create = await player();
  const data = new ArrayBuffer(8);
  await create(data, 0.5, events());
  await create(new ArrayBuffer(8), 1, events());
  expect(audio.contexts).toHaveLength(1);
  expect(audio.addModule).toHaveBeenCalledOnce();
  expect(audio.addModule).toHaveBeenCalledWith('/openmpt/processor.js');
  expect(audio.nodes).toHaveLength(2);
  expect(audio.nodes[0].name).toBe('module-processor');
  expect(audio.nodes[0].options.outputChannelCount).toEqual([2]);
  // The file is transferred to the audio thread, not copied.
  expect(audio.nodes[0].port.postMessage).toHaveBeenCalledWith(
    { type: 'load', data },
    [data],
  );
  expect(audio.contexts[0].gains.map((gain) => gain.gain.value)).toEqual([
    0.25, 1,
  ]);
});

it('controls the worklet and forwards its messages', async () => {
  const create = await player();
  const handlers = events();
  const module = await create(new ArrayBuffer(8), 1, handlers);
  const [node] = audio.nodes;
  const [context] = audio.contexts;
  module.play();
  expect(context.resume).toHaveBeenCalled();
  module.seek(12.5);
  module.pause();
  expect(node.port.postMessage.mock.calls.slice(1).map(([m]) => m)).toEqual([
    { type: 'play' },
    { type: 'seek', seconds: 12.5 },
    { type: 'pause' },
  ]);
  module.setVolume(0.5);
  expect(context.gains[0].gain.value).toBe(0.25);

  const position = {
    type: 'position',
    seconds: 1,
    order: 0,
    pattern: 2,
    row: 3,
  };
  node.port.onmessage!({ data: position });
  expect(handlers.onposition).toHaveBeenCalledWith(position);
  const levels = new Float32Array([0.5, 0]);
  const notes = new Uint8Array([1, 0]);
  node.port.onmessage!({ data: { type: 'levels', levels, notes } });
  expect(handlers.onlevels).toHaveBeenCalledWith(levels, notes);
  node.port.onmessage!({ data: { type: 'end' } });
  expect(handlers.onend).toHaveBeenCalled();
  node.port.onmessage!({ data: { type: 'error', message: 'broken' } });
  expect(handlers.onerror).toHaveBeenCalledWith('broken');
  node.onprocessorerror!();
  expect(handlers.onerror).toHaveBeenLastCalledWith('the player failed');
});

it('frees the node on dispose and suspends audio when no player is left', async () => {
  const create = await player();
  const first = await create(new ArrayBuffer(8), 1, events());
  const second = await create(new ArrayBuffer(8), 1, events());
  const [context] = audio.contexts;
  first.dispose();
  first.dispose();
  expect(audio.nodes[0].port.postMessage).toHaveBeenLastCalledWith({
    type: 'dispose',
  });
  expect(audio.nodes[0].disconnect).toHaveBeenCalledOnce();
  expect(context.suspend).not.toHaveBeenCalled();
  second.dispose();
  expect(context.suspend).toHaveBeenCalledOnce();
});

it('reports a window without audio worklets', async () => {
  vi.stubGlobal('AudioWorkletNode', undefined);
  const create = await player();
  await expect(create(new ArrayBuffer(8), 1, events())).rejects.toThrow(
    'this window cannot play audio',
  );
});

it('closes the context when the worklet fails to load, and tries again later', async () => {
  audio.addModule.mockRejectedValueOnce(new Error('blocked'));
  const create = await player();
  await expect(create(new ArrayBuffer(8), 1, events())).rejects.toThrow(
    'blocked',
  );
  expect(audio.contexts[0].close).toHaveBeenCalled();
  await create(new ArrayBuffer(8), 1, events());
  expect(audio.contexts).toHaveLength(2);
});
