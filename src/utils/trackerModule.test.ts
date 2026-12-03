import { describe, expect, it } from 'vitest';
import { formatTime, readModuleInfo } from './trackerModule';
import { libopenmpt, protrackerModule } from '../test/modules';

describe('readModuleInfo', () => {
  it('reads the song information of a module', async () => {
    const lib = await libopenmpt();
    const info = readModuleInfo(lib, protrackerModule());
    expect(info).toMatchObject({
      title: 'test song',
      format: 'ProTracker MOD (M.K.)',
      artist: '',
      message: '',
      channels: 4,
      patterns: 1,
      orders: 1,
      subsongs: 1,
      // Blank names between others stay; trailing ones are dropped.
      samples: ['square wave', '', 'greetings!'],
      instruments: [],
    });
    expect(info.duration).toBeCloseTo(7.68);
  });

  it('measures all subsongs together, as the player plays them', async () => {
    const lib = await libopenmpt();
    const info = readModuleInfo(lib, protrackerModule({ subsongs: 2 }));
    expect(info.subsongs).toBe(2);
    expect(info.duration).toBeCloseTo(2 * 7.68);
  });

  it('rejects files libopenmpt cannot read', async () => {
    const lib = await libopenmpt();
    expect(() =>
      readModuleInfo(lib, new TextEncoder().encode('module example').buffer),
    ).toThrow('This file is not a module libopenmpt can play');
  });
});

describe('formatTime', () => {
  it('shows minutes and seconds, and hours for long songs', () => {
    expect(formatTime(0)).toBe('0:00');
    expect(formatTime(83.9)).toBe('1:23');
    expect(formatTime(3723)).toBe('1:02:03');
    expect(formatTime(Number.NaN)).toBe('0:00');
  });
});
