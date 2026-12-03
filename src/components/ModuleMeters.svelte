<script lang="ts">
  import { onMount } from 'svelte';
  import { Meters } from '../utils/meters';

  let { channels }: { channels: number } = $props();

  let canvas: HTMLCanvasElement;
  let meters: Meters | undefined;
  let frame = 0;
  let last = 0;
  let gradient: CanvasGradient | undefined;
  let colors = { track: '', gap: '', peak: '' };

  /**
   * Shows the levels the player reported (0 to about 1 per channel); bars
   * jump for channels with 1 in `notes`.
   */
  export function update(levels: Float32Array, notes?: Uint8Array) {
    meters?.set(levels, notes);
    if (!frame) {
      last = performance.now();
      frame = requestAnimationFrame(step);
    }
  }

  function step(now: number) {
    frame = 0;
    if (!meters) return;
    const moving = meters.step(Math.min(0.1, (now - last) / 1000));
    last = now;
    draw();
    // Stop animating once every bar rests at zero; the next update wakes it.
    if (moving) frame = requestAnimationFrame(step);
  }

  function draw() {
    const context = canvas.getContext('2d');
    if (!context || !meters) return;
    const { width, height } = canvas;
    const scale = window.devicePixelRatio || 1;
    context.clearRect(0, 0, width, height);
    const count = meters.channels;
    if (!count || !width || !height) return;
    // The bars fill the width, like the position slider below them.
    const gap = Math.round((count > 32 ? 1 : count > 16 ? 2 : 4) * scale);
    const bar = (width - gap * (count - 1)) / count;
    const segment = Math.round(4 * scale);
    const line = Math.max(1, Math.round(scale));
    for (let channel = 0; channel < count; channel++) {
      const x = Math.round(channel * (bar + gap));
      const w = Math.max(1, Math.round(bar));
      context.fillStyle = colors.track;
      context.fillRect(x, 0, w, height);
      const level = Math.round(meters.shown[channel] * height);
      context.fillStyle = gradient ?? colors.peak;
      context.fillRect(x, height - level, w, level);
      const peak = meters.peak[channel];
      if (peak > 0) {
        context.fillStyle = colors.peak;
        const y = Math.min(height - 2 * line, Math.round((1 - peak) * height));
        context.fillRect(x, y, w, 2 * line);
      }
    }
    // LED segments: thin lines across all bars.
    context.fillStyle = colors.gap;
    for (let y = height - segment; y > 0; y -= segment)
      context.fillRect(0, y, width, line);
  }

  function resize() {
    const scale = window.devicePixelRatio || 1;
    canvas.width = Math.round(canvas.clientWidth * scale);
    canvas.height = Math.round(canvas.clientHeight * scale);
    const style = getComputedStyle(canvas);
    colors = {
      track: style.getPropertyValue('--meter-track').trim(),
      gap: style.getPropertyValue('--meter-gap').trim(),
      peak: style.getPropertyValue('--meter-peak').trim(),
    };
    const context = canvas.getContext('2d');
    gradient = context?.createLinearGradient(0, canvas.height, 0, 0);
    gradient?.addColorStop(0, '#3f9f7f');
    gradient?.addColorStop(0.65, '#e2c15b');
    gradient?.addColorStop(1, '#e06c75');
    draw();
  }

  onMount(() => {
    meters = new Meters(channels);
    const observer = new ResizeObserver(resize);
    observer.observe(canvas);
    resize();
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      frame = 0;
    };
  });
</script>

<!-- Decorative: the music itself carries this information. -->
<canvas class="module-meters" bind:this={canvas} aria-hidden="true"></canvas>

<style>
  .module-meters {
    --meter-track: #232a37;
    --meter-gap: var(--bg-bar);
    --meter-peak: #f0f4fb;
    display: block;
    width: 100%;
    height: 48px;
  }
</style>
