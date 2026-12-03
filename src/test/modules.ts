import type { Libopenmpt } from '../utils/trackerModule';

let library: Promise<Libopenmpt> | undefined;

/** The real libopenmpt build, which also runs in Node. */
export function libopenmpt(): Promise<Libopenmpt> {
  library ??= import('chiptune3/libopenmpt.worklet.js').then(
    (module: { default: () => Promise<Libopenmpt> }) => module.default(),
  );
  return library;
}

/**
 * 4-channel ProTracker module "test song": one 64-row pattern (7.68 s) that
 * plays a looped square wave on its first row. Sample 1 is "square wave",
 * sample 3 "greetings!", the other 29 are empty.
 *
 * With `subsongs: 2` the first pattern ends by jumping back to itself, so
 * the second pattern in the order list is a second subsong of 7.68 s, as in
 * demo music that keeps several tunes in one file.
 */
export function protrackerModule({ subsongs = 1 } = {}): ArrayBuffer {
  const patterns = subsongs;
  const patternData = 1084;
  const sampleData = patternData + patterns * 1024;
  const bytes = new Uint8Array(sampleData + 32);
  const write = (text: string, at: number) =>
    [...text].forEach((char, i) => (bytes[at + i] = char.charCodeAt(0)));
  const sample = (index: number) => 20 + index * 30;
  const cell = (pattern: number, row: number, channel: number) =>
    patternData + pattern * 1024 + (row * 4 + channel) * 4;
  write('test song', 0);
  write('square wave', sample(0));
  bytes[sample(0) + 23] = 16; // length in words
  bytes[sample(0) + 25] = 64; // volume
  bytes[sample(0) + 29] = 16; // loop length in words
  write('greetings!', sample(2));
  bytes[950] = patterns; // song length
  bytes[951] = 127;
  for (let order = 0; order < patterns; order++) bytes[952 + order] = order;
  write('M.K.', 1080);
  for (let pattern = 0; pattern < patterns; pattern++) {
    // Row 0, channel 0: sample 1 at period 428 (C-2).
    const note = cell(pattern, 0, 0);
    bytes[note] = 428 >> 8;
    bytes[note + 1] = 428 & 0xff;
    bytes[note + 2] = 1 << 4;
  }
  // Last row of pattern 0, channel 1: B00, jump to order 0.
  if (subsongs > 1) bytes[cell(0, 63, 1) + 2] = 0x0b;
  bytes.fill(100, sampleData, sampleData + 16);
  bytes.fill(156, sampleData + 16);
  return bytes.buffer;
}
