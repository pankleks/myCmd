/**
 * Song information of tracker modules (MOD, S3M, XM, IT), read with the
 * libopenmpt WebAssembly build from the chiptune3 package. The same file
 * plays the module in the audio worklet (public/openmpt/processor.js).
 */

/** Copied from node_modules/chiptune3 by scripts/prepare-public.mjs. */
export const OPENMPT_BASE = '/openmpt/';

/** The parts of libopenmpt's C API that myCmd uses. Strings are pointers. */
export interface Libopenmpt {
  HEAPU8: Uint8Array;
  _malloc(size: number): number;
  _free(pointer: number): void;
  stackSave(): number;
  stackRestore(stack: number): void;
  stackAlloc(size: number): number;
  UTF8ToString(pointer: number): string;
  _openmpt_free_string(pointer: number): void;
  _openmpt_module_create_from_memory(
    data: number,
    size: number,
    log: number,
    user: number,
    ctls: number,
  ): number;
  _openmpt_module_destroy(module: number): void;
  _openmpt_module_get_metadata(module: number, key: number): number;
  _openmpt_module_select_subsong(module: number, subsong: number): number;
  _openmpt_module_get_duration_seconds(module: number): number;
  _openmpt_module_get_num_channels(module: number): number;
  _openmpt_module_get_num_patterns(module: number): number;
  _openmpt_module_get_num_orders(module: number): number;
  _openmpt_module_get_num_subsongs(module: number): number;
  _openmpt_module_get_num_samples(module: number): number;
  _openmpt_module_get_num_instruments(module: number): number;
  _openmpt_module_get_sample_name(module: number, index: number): number;
  _openmpt_module_get_instrument_name(module: number, index: number): number;
}

export interface ModuleInfo {
  title: string;
  /** For example "ProTracker MOD (M.K.)" or "Impulse Tracker". */
  format: string;
  tracker: string;
  artist: string;
  /** The song message; empty for formats without one. */
  message: string;
  /** Seconds, of all subsongs together. */
  duration: number;
  channels: number;
  patterns: number;
  orders: number;
  subsongs: number;
  /** Authors often write their greetings into these names. */
  samples: string[];
  instruments: string[];
}

let library: Promise<Libopenmpt> | undefined;

/** Loads libopenmpt once per window; a failed load is tried again. */
export function loadLibopenmpt(): Promise<Libopenmpt> {
  if (!library) {
    library = import(
      /* @vite-ignore */ `${OPENMPT_BASE}libopenmpt.worklet.js`
    ).then((module: { default: () => Promise<Libopenmpt> }) =>
      module.default(),
    );
    library.catch(() => (library = undefined));
  }
  return library;
}

export function readModuleInfo(lib: Libopenmpt, data: ArrayBuffer): ModuleInfo {
  const bytes = new Uint8Array(data);
  const file = lib._malloc(bytes.length);
  if (!file) throw new Error('Not enough memory to read this module');
  let module = 0;
  try {
    lib.HEAPU8.set(bytes, file);
    module = lib._openmpt_module_create_from_memory(
      file,
      bytes.length,
      0,
      0,
      0,
    );
  } finally {
    lib._free(file);
  }
  if (!module) throw new Error('This file is not a module libopenmpt can play');
  try {
    // The player plays all subsongs one after another (-1), so measure the
    // same: libopenmpt would pick only the first, which in demo music (for
    // example Second Reality's S3M files) is a second-long jingle.
    lib._openmpt_module_select_subsong(module, -1);
    // libopenmpt allocates every string it returns; free each one.
    const text = (pointer: number) => {
      const value = lib.UTF8ToString(pointer);
      lib._openmpt_free_string(pointer);
      return value;
    };
    const metadata = (key: string) => {
      const stack = lib.stackSave();
      try {
        const name = lib.stackAlloc(key.length + 1);
        for (let i = 0; i < key.length; i++)
          lib.HEAPU8[name + i] = key.charCodeAt(i);
        lib.HEAPU8[name + key.length] = 0;
        return text(lib._openmpt_module_get_metadata(module, name)).trim();
      } finally {
        lib.stackRestore(stack);
      }
    };
    const names = (count: number, name: (index: number) => number) =>
      trimEmpty(Array.from({ length: count }, (_, i) => text(name(i))));
    return {
      title: metadata('title'),
      format: metadata('type_long'),
      tracker: metadata('tracker'),
      artist: metadata('artist'),
      message: metadata('message_raw'),
      duration: lib._openmpt_module_get_duration_seconds(module),
      channels: lib._openmpt_module_get_num_channels(module),
      patterns: lib._openmpt_module_get_num_patterns(module),
      orders: lib._openmpt_module_get_num_orders(module),
      subsongs: lib._openmpt_module_get_num_subsongs(module),
      samples: names(lib._openmpt_module_get_num_samples(module), (i) =>
        lib._openmpt_module_get_sample_name(module, i),
      ),
      instruments: names(lib._openmpt_module_get_num_instruments(module), (i) =>
        lib._openmpt_module_get_instrument_name(module, i),
      ),
    };
  } finally {
    lib._openmpt_module_destroy(module);
  }
}

/** Keeps blank names between others: authors use them as empty lines. */
function trimEmpty(names: string[]) {
  let end = names.length;
  while (end && !names[end - 1].trim()) end--;
  return names.slice(0, end);
}

/** 83.4 → "1:23"; 3723 → "1:02:03". */
export function formatTime(seconds: number) {
  const whole = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0));
  const s = String(whole % 60).padStart(2, '0');
  const minutes = Math.floor(whole / 60);
  return minutes < 60
    ? `${minutes}:${s}`
    : `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}:${s}`;
}
