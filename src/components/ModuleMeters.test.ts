// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import ModuleMeters from './ModuleMeters.svelte';

// A 2D context that records the bars drawn in the track colour's turn.
const drawn: { style: unknown; x: number; y: number; w: number; h: number }[] =
  [];
const context = {
  fillStyle: '' as unknown,
  clearRect: vi.fn(() => (drawn.length = 0)),
  fillRect: vi.fn((x: number, y: number, w: number, h: number) =>
    drawn.push({ style: context.fillStyle, x, y, w, h }),
  ),
  createLinearGradient: () => ({ addColorStop() {} }),
};
let frames: FrameRequestCallback[] = [];
let target: HTMLDivElement;
let component: ReturnType<typeof ModuleMeters> | undefined;

beforeEach(() => {
  frames = [];
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) =>
    frames.push(callback),
  );
  vi.stubGlobal('cancelAnimationFrame', vi.fn());
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    context as unknown as CanvasRenderingContext2D,
  );
  // 4 bars of 100 px with 4 px gaps fit 412 px; 100 px high.
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(412);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(100);
  target = document.createElement('div');
  document.body.append(target);
});
afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  target.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function meters() {
  component = mount(ModuleMeters, { target, props: { channels: 4 } });
  flushSync();
  return component;
}

/** Runs the pending animation frame at `time` milliseconds. */
function frame(time: number) {
  const pending = frames;
  frames = [];
  pending.forEach((callback) => callback(time));
}

/** Heights of the level bars (gradient fills), one per channel. */
const bars = () =>
  drawn.filter((rect) => typeof rect.style === 'object').map((rect) => rect.h);

it('draws an empty track per channel until levels arrive', () => {
  meters();
  const tracks = drawn.filter((rect) => rect.h === 100 && rect.y === 0);
  expect(tracks.map((rect) => rect.x)).toEqual([0, 104, 208, 312]);
  expect(frames).toHaveLength(0);
});

it('animates the bars from the levels and stops when they rest', () => {
  const instance = meters();
  vi.spyOn(performance, 'now').mockReturnValue(0);
  instance.update(
    new Float32Array([1, 10 ** (-18 / 20), 0, 0]),
    new Uint8Array([1, 1, 0, 0]),
  );
  frame(16); // 16 ms of falling at 2.5 heights per second
  expect(bars()).toEqual([96, 46, 0, 0]);
  instance.update(new Float32Array(4), new Uint8Array(4));
  frame(116);
  expect(bars()).toEqual([71, 21, 0, 0]);
  for (let time = 216; frames.length; time += 100) frame(time);
  expect(bars()).toEqual([0, 0, 0, 0]);
});

it('stops animating when it closes', async () => {
  const instance = meters();
  instance.update(new Float32Array([1, 1, 1, 1]));
  await unmount(component!);
  component = undefined;
  expect(cancelAnimationFrame).toHaveBeenCalled();
});
