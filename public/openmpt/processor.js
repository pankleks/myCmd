// Audio worklet that plays one tracker module with libopenmpt; controlled by
// src/utils/modulePlayer.ts. libopenmpt.worklet.js is copied next to this
// file from the chiptune3 package by scripts/prepare-public.mjs.
import createLibopenmpt from './libopenmpt.worklet.js';

const library = createLibopenmpt();
/** Seconds between position messages. */
const POSITION_INTERVAL = 0.1;
/** Seconds between channel level messages, for the meters. */
const LEVELS_INTERVAL = 1 / 30;

class ModuleProcessor extends AudioWorkletProcessor {
  lib = undefined;
  module = 0;
  left = 0;
  right = 0;
  capacity = 0;
  duration = 0;
  playing = false;
  ended = false;
  disposed = false;
  sincePosition = 0;
  sinceLevels = 0;
  channels = 0;
  /** Channels with a new note since the last levels message. */
  notes = new Uint8Array(0);
  row = -1;
  pattern = -1;

  constructor() {
    super();
    // Messages wait for libopenmpt and keep their order.
    this.port.onmessage = ({ data }) => {
      library
        .then((lib) => this.handle(lib, data))
        .catch((error) => this.fail(error?.message ?? String(error)));
    };
  }

  handle(lib, message) {
    if (this.disposed) return;
    this.lib = lib;
    switch (message.type) {
      case 'load':
        this.load(lib, new Uint8Array(message.data));
        break;
      case 'play':
        if (!this.module) return;
        if (this.ended)
          lib._openmpt_module_set_position_seconds(this.module, 0);
        this.ended = false;
        this.playing = true;
        break;
      case 'pause':
        this.playing = false;
        if (this.module) this.postLevels(true);
        break;
      case 'seek':
        if (!this.module) return;
        lib._openmpt_module_set_position_seconds(this.module, message.seconds);
        this.ended = false;
        this.row = this.pattern = -1;
        this.postPosition();
        break;
      case 'dispose':
        this.free();
        this.disposed = true;
        break;
    }
  }

  load(lib, bytes) {
    this.free();
    const file = lib._malloc(bytes.length);
    if (!file) return this.fail('Not enough memory to play this module');
    lib.HEAPU8.set(bytes, file);
    this.module = lib._openmpt_module_create_from_memory(
      file,
      bytes.length,
      0,
      0,
      0,
    );
    lib._free(file);
    if (!this.module) return this.fail('libopenmpt cannot play this file');
    // All subsongs, one after another: in demo music the first one is
    // often a short jingle (see src/utils/trackerModule.ts).
    lib._openmpt_module_select_subsong(this.module, -1);
    // Play once; the viewer offers Play again at the end.
    lib._openmpt_module_set_repeat_count(this.module, 0);
    // After a seek, libopenmpt forgets which rows it played and can run on
    // past the end of a song that loops, so also stop at its length.
    this.duration = lib._openmpt_module_get_duration_seconds(this.module);
    this.channels = lib._openmpt_module_get_num_channels(this.module);
    this.notes = new Uint8Array(this.channels);
    this.row = this.pattern = -1;
  }

  /** Marks the channels whose current pattern row starts a note. */
  findNotes() {
    const { lib, module } = this;
    const row = lib._openmpt_module_get_current_row(module);
    const pattern = lib._openmpt_module_get_current_pattern(module);
    if (row === this.row && pattern === this.pattern) return;
    this.row = row;
    this.pattern = pattern;
    for (let channel = 0; channel < this.channels; channel++) {
      // Command 0 is the note (1 to 120; higher values stop notes),
      // command 1 the instrument, which restarts the note in MODs.
      const note = lib._openmpt_module_get_pattern_row_channel_command(
        module,
        pattern,
        row,
        channel,
        0,
      );
      const instrument = lib._openmpt_module_get_pattern_row_channel_command(
        module,
        pattern,
        row,
        channel,
        1,
      );
      if ((note > 0 && note <= 120) || instrument > 0) this.notes[channel] = 1;
    }
  }

  free() {
    const lib = this.lib;
    if (!lib) return;
    if (this.module) lib._openmpt_module_destroy(this.module);
    if (this.left) lib._free(this.left);
    if (this.right) lib._free(this.right);
    this.module = this.left = this.right = this.capacity = 0;
    this.playing = false;
  }

  fail(message) {
    this.free();
    this.port.postMessage({ type: 'error', message });
  }

  postPosition() {
    const { lib, module } = this;
    this.sincePosition = 0;
    this.port.postMessage({
      type: 'position',
      seconds: lib._openmpt_module_get_position_seconds(module),
      order: lib._openmpt_module_get_current_order(module),
      pattern: lib._openmpt_module_get_current_pattern(module),
      row: lib._openmpt_module_get_current_row(module),
    });
  }

  /**
   * Each channel's current level (0 to about 1) and whether it started a
   * note since the last message; all zero when silent.
   */
  postLevels(silent = false) {
    this.sinceLevels = 0;
    const levels = new Float32Array(this.channels);
    const notes = silent ? new Uint8Array(this.channels) : this.notes;
    if (!silent)
      for (let channel = 0; channel < this.channels; channel++)
        levels[channel] = this.lib._openmpt_module_get_current_channel_vu_mono(
          this.module,
          channel,
        );
    this.notes = new Uint8Array(this.channels);
    this.port.postMessage({ type: 'levels', levels, notes }, [
      levels.buffer,
      notes.buffer,
    ]);
  }

  process(_inputs, outputs) {
    if (this.disposed) return false;
    const { lib } = this;
    if (!this.playing || !this.module || !lib) return true;
    const [left, right] = outputs[0];
    const frames = left.length;
    if (frames > this.capacity) {
      if (this.left) lib._free(this.left);
      if (this.right) lib._free(this.right);
      this.left = lib._malloc(4 * frames);
      this.right = lib._malloc(4 * frames);
      this.capacity = frames;
      if (!this.left || !this.right) {
        this.fail('Not enough memory to play this module');
        return true;
      }
    }
    const rendered = lib._openmpt_module_read_float_stereo(
      this.module,
      sampleRate,
      frames,
      this.left,
      this.right,
    );
    // Read HEAPF32 after rendering: memory growth replaces the array.
    left.set(lib.HEAPF32.subarray(this.left >> 2, (this.left >> 2) + rendered));
    right?.set(
      lib.HEAPF32.subarray(this.right >> 2, (this.right >> 2) + rendered),
    );
    this.sincePosition += rendered;
    this.sinceLevels += rendered;
    const position = lib._openmpt_module_get_position_seconds(this.module);
    if (rendered < frames || position >= this.duration) {
      this.playing = false;
      this.ended = true;
      this.postPosition();
      this.postLevels(true);
      this.port.postMessage({ type: 'end' });
      return true;
    }
    this.findNotes();
    if (this.sincePosition >= sampleRate * POSITION_INTERVAL)
      this.postPosition();
    if (this.sinceLevels >= sampleRate * LEVELS_INTERVAL) this.postLevels();
    return true;
  }
}

registerProcessor('module-processor', ModuleProcessor);
