import { beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { libopenmpt, protrackerModule } from '../test/modules';

// The audio worklet in public/openmpt, with real libopenmpt and fake
// AudioWorkletGlobalScope globals.
interface Processor {
  port: {
    onmessage: (event: { data: unknown }) => void;
    postMessage: ReturnType<typeof vi.fn>;
  };
  process(inputs: unknown, outputs: Float32Array[][]): boolean;
}
let Processor: new () => Processor;
let processor: Processor;

beforeAll(async () => {
  vi.stubGlobal('sampleRate', 48000);
  vi.stubGlobal(
    'AudioWorkletProcessor',
    class {
      port = { onmessage: undefined, postMessage: vi.fn() };
    },
  );
  vi.stubGlobal('registerProcessor', (name: string, type: typeof Processor) => {
    expect(name).toBe('module-processor');
    Processor = type;
  });
  const path = '../../public/openmpt/processor.js';
  await import(/* @vite-ignore */ path);
  await libopenmpt();
});

beforeEach(() => {
  processor = new Processor();
});

async function send(data: unknown) {
  processor.port.onmessage({ data });
  // Messages wait for libopenmpt; it is loaded, so one task is enough.
  await new Promise((resolve) => setTimeout(resolve));
}

function render(quanta = 1) {
  const output = [new Float32Array(128), new Float32Array(128)];
  let alive = true;
  for (let i = 0; i < quanta; i++) alive = processor.process([], [output]);
  return { output, alive };
}

const messages = (type: string) =>
  processor.port.postMessage.mock.calls
    .map(([message]) => message)
    .filter((message) => message.type === type);

it('stays silent until Play, then renders the module', async () => {
  await send({ type: 'load', data: protrackerModule() });
  expect(render().output[0].some(Boolean)).toBe(false);
  await send({ type: 'play' });
  const { output, alive } = render();
  expect(alive).toBe(true);
  expect(output[0].some(Boolean)).toBe(true);
  expect(output[1].some(Boolean)).toBe(true);
  await send({ type: 'pause' });
  expect(render().output[0].some(Boolean)).toBe(false);
  expect(messages('error')).toEqual([]);
});

it('reports the position about ten times per second', async () => {
  await send({ type: 'load', data: protrackerModule() });
  await send({ type: 'play' });
  render(Math.ceil(48000 / 128)); // one second
  const positions = messages('position');
  // Every 38 render quanta of 128 frames: 9 times in 375 quanta.
  expect(positions.length).toBe(9);
  expect(positions.at(-1).seconds).toBeCloseTo((9 * 38 * 128) / 48000);
  // Speed 6 at 125 BPM: 6 ticks of 20 ms, so one row every 0.12 s.
  expect(positions.at(-1)).toMatchObject({ order: 0, pattern: 0, row: 7 });
});

it('reports channel levels about 30 times per second, and silence on pause', async () => {
  await send({ type: 'load', data: protrackerModule() });
  await send({ type: 'play' });
  render(Math.ceil(48000 / 128)); // one second
  const levels = messages('levels').map((message) => [...message.levels]);
  // Every 13 render quanta of 128 frames: 28 times in 375 quanta.
  expect(levels).toHaveLength(28);
  // Only the first of the 4 channels plays a note.
  expect(levels.at(-1)).toHaveLength(4);
  expect(levels.at(-1)![0]).toBeGreaterThan(0.1);
  expect(levels.at(-1)!.slice(1)).toEqual([0, 0, 0]);
  // The note on row 0 of channel 1 is reported once, for the meters.
  const notes = messages('levels').map((message) => [...message.notes]);
  expect(notes[0]).toEqual([1, 0, 0, 0]);
  expect(
    notes
      .slice(1)
      .flat()
      .every((note) => note === 0),
  ).toBe(true);
  await send({ type: 'pause' });
  expect([...messages('levels').at(-1).levels]).toEqual([0, 0, 0, 0]);
});

it('seeks, ends once, and plays again from the start', async () => {
  await send({ type: 'load', data: protrackerModule() });
  // libopenmpt seeks to a row; rows are 0.12 s apart in this module.
  await send({ type: 'seek', seconds: 7.5 });
  expect(messages('position').at(-1).seconds).toBeCloseTo(7.5, 0);
  expect(messages('position').at(-1).row).toBeGreaterThanOrEqual(62);
  await send({ type: 'play' });
  render(100);
  expect(messages('end')).toHaveLength(1);
  expect(render().output[0].some(Boolean)).toBe(false);
  await send({ type: 'play' });
  expect(render().output[0].some(Boolean)).toBe(true);
  render(40);
  expect(messages('position').at(-1).seconds).toBeLessThan(1);
});

it('plays every subsong, not only the first', async () => {
  await send({ type: 'load', data: protrackerModule({ subsongs: 2 }) });
  await send({ type: 'seek', seconds: 10 });
  expect(messages('position').at(-1)).toMatchObject({ order: 1, pattern: 1 });
  await send({ type: 'play' });
  expect(render().output[0].some(Boolean)).toBe(true);
  render(Math.ceil((10 * 48000) / 128));
  // After a seek libopenmpt would run on into the first subsong again.
  expect(messages('end')).toHaveLength(1);
  expect(messages('position').at(-1).seconds).toBeCloseTo(2 * 7.68, 1);
});

it('continues from the first subsong into the next after a seek', async () => {
  await send({ type: 'load', data: protrackerModule({ subsongs: 2 }) });
  await send({ type: 'seek', seconds: 4 });
  await send({ type: 'play' });
  render(Math.ceil((5 * 48000) / 128));
  expect(messages('position').at(-1)).toMatchObject({ order: 1, pattern: 1 });
  expect(messages('end')).toHaveLength(0);
});

it('reports files libopenmpt cannot play', async () => {
  await send({ type: 'load', data: new ArrayBuffer(64) });
  expect(messages('error')).toEqual([
    { type: 'error', message: 'libopenmpt cannot play this file' },
  ]);
  await send({ type: 'play' });
  expect(render().output[0].some(Boolean)).toBe(false);
});

it('stops processing after dispose', async () => {
  await send({ type: 'load', data: protrackerModule() });
  await send({ type: 'play' });
  await send({ type: 'dispose' });
  expect(render().alive).toBe(false);
});
