import { describe, expect, it } from 'vitest';
import { Meters, meterHeight } from './meters';

describe('meterHeight', () => {
  it('shows 36 dB: full scale is full, -18 dB half, quieter is empty', () => {
    expect(meterHeight(1)).toBe(1);
    expect(meterHeight(1.3)).toBe(1);
    expect(meterHeight(10 ** (-18 / 20))).toBeCloseTo(0.5);
    expect(meterHeight(10 ** (-40 / 20))).toBe(0);
    expect(meterHeight(0)).toBe(0);
    expect(meterHeight(Number.NaN)).toBe(0);
  });
});

describe('Meters', () => {
  it('jumps on a new note and falls quickly while the note still sounds', () => {
    const meters = new Meters(2);
    meters.set([1, 0], [1, 0]);
    expect([...meters.shown]).toEqual([1, 0]);
    meters.step(0.1);
    expect(meters.shown[0]).toBeCloseTo(0.75);
    // The same level without a new note: the bar keeps falling.
    meters.set([1, 0], [0, 0]);
    meters.step(0.1);
    expect(meters.shown[0]).toBeCloseTo(0.5);
    meters.set([1, 0], [1, 0]);
    expect(meters.shown[0]).toBe(1);
  });

  it('also jumps when a channel gets clearly louder without a note', () => {
    const meters = new Meters(1);
    meters.set([10 ** (-18 / 20)]);
    expect(meters.shown[0]).toBeCloseTo(0.5);
    meters.step(0.1);
    meters.set([10 ** (-17 / 20)]); // under 0.1 higher: no jump
    expect(meters.shown[0]).toBeCloseTo(0.25);
    meters.set([1]);
    expect(meters.shown[0]).toBe(1);
  });

  it('keeps the peak for a moment before it falls', () => {
    const meters = new Meters(1);
    meters.set([1], [1]);
    meters.step(0.5);
    expect(meters.peak[0]).toBe(1);
    meters.step(0.5); // the hold ends
    meters.step(0.5);
    expect(meters.peak[0]).toBeCloseTo(0.5);
  });

  it('stops once every bar and peak rests at zero', () => {
    const meters = new Meters(3);
    expect(meters.step(0.016)).toBe(false);
    meters.set([0.5], [1]);
    expect(meters.step(0.016)).toBe(true);
    let moving = true;
    for (let i = 0; i < 100 && moving; i++) moving = meters.step(0.1);
    expect(moving).toBe(false);
  });
});
