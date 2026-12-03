/**
 * Channel level meters in the style of trackers: a bar jumps up when its
 * channel starts a note and then falls quickly, even while the note still
 * sounds. A peak mark waits a moment before it falls too.
 */

/** Decibels between an empty and a full bar. */
const RANGE_DB = 36;
/** Bar heights per second. */
const FALL = 2.5;
const PEAK_FALL = 1;
/** Seconds a peak mark stays before it falls. */
const PEAK_HOLD = 0.6;
/** A rise this large also counts as a new note (effects can restart one). */
const RISE = 0.1;

/** Level (amplitude, 1 = full scale) to bar height (0 to 1), in decibels. */
export function meterHeight(level: number) {
  if (!(level > 0)) return 0;
  return Math.min(1, Math.max(0, 1 + (20 * Math.log10(level)) / RANGE_DB));
}

export class Meters {
  /** Heights drawn now. */
  readonly shown: Float32Array;
  readonly peak: Float32Array;
  /** Height of each channel's last reported level. */
  private readonly level: Float32Array;
  private readonly hold: Float32Array;

  constructor(readonly channels: number) {
    this.shown = new Float32Array(channels);
    this.peak = new Float32Array(channels);
    this.level = new Float32Array(channels);
    this.hold = new Float32Array(channels);
  }

  /** Bars jump to the level of channels that started a note or got louder. */
  set(levels: ArrayLike<number>, notes?: ArrayLike<number>) {
    for (let channel = 0; channel < this.channels; channel++) {
      const height = meterHeight(levels[channel] ?? 0);
      if (notes?.[channel] || height > this.level[channel] + RISE) {
        this.shown[channel] = Math.max(this.shown[channel], height);
        if (height >= this.peak[channel]) {
          this.peak[channel] = height;
          this.hold[channel] = PEAK_HOLD;
        }
      }
      this.level[channel] = height;
    }
  }

  /** Moves the bars on by `seconds`; false once every bar rests at zero. */
  step(seconds: number) {
    let moving = false;
    for (let channel = 0; channel < this.channels; channel++) {
      const shown = Math.max(0, this.shown[channel] - FALL * seconds);
      this.shown[channel] = shown;
      if (this.hold[channel] > 0) {
        this.hold[channel] = Math.max(0, this.hold[channel] - seconds);
      } else {
        this.peak[channel] = Math.max(
          shown,
          this.peak[channel] - PEAK_FALL * seconds,
        );
      }
      if (shown > 0 || this.peak[channel] > 0) moving = true;
    }
    return moving;
  }
}
