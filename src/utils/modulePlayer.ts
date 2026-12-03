import { OPENMPT_BASE } from './trackerModule';

export interface ModulePosition {
  seconds: number;
  /** Zero-based, as trackers show them. */
  order: number;
  pattern: number;
  row: number;
}

export interface ModulePlayerEvents {
  onposition: (position: ModulePosition) => void;
  onend: () => void;
  onerror: (message: string) => void;
  /**
   * Each channel's level about 30 times per second (zeros when stopped),
   * and 1 for channels that started a note since the last call.
   */
  onlevels?: (levels: Float32Array, notes: Uint8Array) => void;
}

export interface ModulePlayer {
  play(): void;
  pause(): void;
  seek(seconds: number): void;
  /** 0 to 1. */
  setVolume(volume: number): void;
  dispose(): void;
}

// One audio context for the whole window: each one loads its own copy of
// libopenmpt, and webviews allow only a few.
let context: Promise<AudioContext> | undefined;
let players = 0;

function sharedContext() {
  if (!context) {
    context = (async () => {
      if (
        typeof AudioContext === 'undefined' ||
        typeof AudioWorkletNode === 'undefined'
      )
        throw new Error('this window cannot play audio');
      const audio = new AudioContext();
      try {
        await audio.audioWorklet.addModule(`${OPENMPT_BASE}processor.js`);
      } catch (cause) {
        void audio.close();
        throw cause;
      }
      return audio;
    })();
    context.catch(() => (context = undefined));
  }
  return context;
}

/** Sliders feel linear when the gain grows with the square. */
const gain = (volume: number) => Math.min(1, Math.max(0, volume)) ** 2;

/** Plays `data`, which is transferred to the audio thread (and detached). */
export async function createModulePlayer(
  data: ArrayBuffer,
  volume: number,
  events: ModulePlayerEvents,
): Promise<ModulePlayer> {
  const audio = await sharedContext();
  const node = new AudioWorkletNode(audio, 'module-processor', {
    numberOfInputs: 0,
    numberOfOutputs: 1,
    outputChannelCount: [2],
  });
  const output = audio.createGain();
  output.gain.value = gain(volume);
  node.connect(output).connect(audio.destination);
  node.port.onmessage = ({ data: message }) => {
    if (message.type === 'levels')
      events.onlevels?.(message.levels, message.notes);
    else if (message.type === 'position') events.onposition(message);
    else if (message.type === 'end') events.onend();
    else if (message.type === 'error') events.onerror(message.message);
  };
  node.onprocessorerror = () => events.onerror('the player failed');
  node.port.postMessage({ type: 'load', data }, [data]);
  players++;
  let disposed = false;
  return {
    play() {
      // Resuming needs a user action in some webviews; F3 or a click is one.
      audio.resume().catch(() => {});
      node.port.postMessage({ type: 'play' });
    },
    pause() {
      node.port.postMessage({ type: 'pause' });
    },
    seek(seconds) {
      node.port.postMessage({ type: 'seek', seconds });
    },
    setVolume(next) {
      output.gain.value = gain(next);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      node.port.postMessage({ type: 'dispose' });
      node.port.onmessage = null;
      node.onprocessorerror = null;
      node.disconnect();
      output.disconnect();
      // Stop the audio thread while nothing plays.
      if (--players === 0) audio.suspend().catch(() => {});
    },
  };
}
