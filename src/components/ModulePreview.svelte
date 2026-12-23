<script module lang="ts">
  /** The next module starts at the volume the user chose last. */
  let lastVolume = 0.8;
</script>

<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import ModuleMeters from './ModuleMeters.svelte';
  import { icons } from '../utils/uiIcons';
  import { errorMessage } from '../filesystem/api';
  import {
    formatTime,
    loadLibopenmpt,
    readModuleInfo,
    type ModuleInfo,
  } from '../utils/trackerModule';
  import {
    createModulePlayer,
    type ModulePlayer,
    type ModulePosition,
  } from '../utils/modulePlayer';

  let {
    name,
    data,
    autoplay = false,
    autofocus = false,
    onerror,
  }: {
    name: string;
    /** The module file; given to the audio thread, so it is detached later. */
    data: ArrayBuffer;
    autoplay?: boolean;
    autofocus?: boolean;
    onerror: (message: string) => void;
  } = $props();

  let host: HTMLDivElement;
  let playButton = $state<HTMLButtonElement>();
  let meters = $state<ReturnType<typeof ModuleMeters>>();
  let info = $state.raw<ModuleInfo>();
  let player = $state.raw<ModulePlayer>();
  let preparing = $state(true);
  let playing = $state(false);
  let position = $state.raw<ModulePosition>({
    seconds: 0,
    order: 0,
    pattern: 0,
    row: 0,
  });
  let volume = $state(lastVolume);
  let notice = $state('');
  let nameLists = $derived(
    info
      ? ([
          ['Instruments', info.instruments],
          ['Samples', info.samples],
        ] as const)
      : [],
  );
  let disposed = false;

  const count = (value: number, word: string) =>
    `${value.toLocaleString()} ${value === 1 ? word : `${word}s`}`;

  async function initialize() {
    try {
      const lib = await loadLibopenmpt();
      if (disposed) return;
      info = readModuleInfo(lib, data);
    } catch (cause) {
      if (!disposed) onerror(`Cannot play module: ${errorMessage(cause)}`);
      return;
    }
    try {
      const created = await createModulePlayer(data, volume, {
        onposition: (next) => (position = next),
        onlevels: (levels, notes) => meters?.update(levels, notes),
        onend: () => (playing = false),
        onerror: (message) => {
          playing = false;
          notice = `Playback stopped: ${message}.`;
        },
      });
      if (disposed) return created.dispose();
      player = created;
      if (autoplay) toggle();
    } catch (cause) {
      if (!disposed)
        notice = `Playback is not available: ${errorMessage(cause)}.`;
    } finally {
      if (!disposed) preparing = false;
    }
    await tick();
    if (!disposed && autofocus)
      (player ? playButton : host)?.focus({ preventScroll: true });
  }

  function toggle() {
    if (!player) return;
    if (playing) player.pause();
    else player.play();
    playing = !playing;
  }

  function seek(seconds: number) {
    position = { ...position, seconds };
    player?.seek(seconds);
  }

  function changeVolume(next: number) {
    volume = lastVolume = next;
    player?.setVolume(next);
  }

  onMount(() => {
    void initialize();
    return () => {
      disposed = true;
      player?.dispose();
    };
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (scrollable song information needs keyboard focus) -->
<div
  class="module-preview"
  bind:this={host}
  role="region"
  aria-label={`Tracker module ${name}`}
  tabindex="0"
>
  {#if info}
    <div class="module-column">
      <div class="module-player" role="group" aria-label="Player">
        <div class="module-transport">
          <button
            type="button"
            class="module-play primary"
            bind:this={playButton}
            disabled={!player}
            onclick={toggle}
            ><Icon
              icon={playing ? icons.pause : icons.play}
              width="16"
              height="16"
            /><span>{playing ? 'Pause' : 'Play'}</span></button
          >
          <span class="module-time"
            >{formatTime(position.seconds)} / {formatTime(info.duration)}</span
          >
          <div class="module-volume" title="Volume">
            <Icon icon={icons['volume-2']} width="16" height="16" />
            <input
              type="range"
              aria-label="Volume"
              min="0"
              max="1"
              step="0.05"
              value={volume}
              oninput={(event) =>
                changeVolume(Number(event.currentTarget.value))}
            />
          </div>
        </div>
        <ModuleMeters channels={info.channels} bind:this={meters} />
        <input
          type="range"
          class="module-seek"
          aria-label="Position"
          aria-valuetext={formatTime(position.seconds)}
          min="0"
          max={info.duration}
          step="0.1"
          value={position.seconds}
          disabled={!player}
          oninput={(event) => seek(Number(event.currentTarget.value))}
        />
        <div class="module-position">
          {`Order ${position.order + 1} of ${info.orders} · Pattern ${position.pattern} · Row ${position.row}`}
        </div>
      </div>
      {#if notice}<div class="module-notice" role="status">{notice}</div>{/if}
      <h3>{info.title || name}</h3>
      <dl class="module-details">
        <dt>Format</dt>
        <dd>{info.format}</dd>
        {#if info.tracker}<dt>Tracker</dt>
          <dd>{info.tracker}</dd>{/if}
        {#if info.artist}<dt>Artist</dt>
          <dd>{info.artist}</dd>{/if}
        <dt>Length</dt>
        <dd>
          {formatTime(info.duration)}{info.subsongs > 1
            ? ` (${info.subsongs} subsongs, played one after another)`
            : ''}
        </dd>
        <dt>Contents</dt>
        <dd>
          {count(info.channels, 'channel')}, {count(info.patterns, 'pattern')}
        </dd>
      </dl>
      {#if info.message}
        <h4>Message</h4>
        <pre class="module-text">{info.message}</pre>
      {/if}
      {#each nameLists as [title, names] (title)}
        {#if names.length}
          <h4>{title}</h4>
          <ol class="module-text module-names">
            {#each names as sample, index (index)}
              <li>
                <span>{String(index + 1).padStart(2, '0')}</span>{sample}
              </li>
            {/each}
          </ol>
        {/if}
      {/each}
    </div>
  {/if}
  {#if !info || preparing}<div class="viewer-loading" role="status">
      Loading player…
    </div>{/if}
</div>

<style>
  /* Plain elements only: this viewer also runs inside the F3 <dialog>, whose
     form rules (dialog label, dialog input, dialog p) must not apply. */
  .module-preview {
    position: absolute;
    inset: 0;
    overflow: auto;
    padding: 24px;
    color: #d6dce7;
    font-size: 14px;
    line-height: 1.4;
  }
  .module-preview:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  .module-column {
    max-width: 720px;
    margin-inline: auto;
  }
  .module-player {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 16px;
    border: 1px solid var(--divider);
    background: var(--bg-bar);
  }
  .module-transport {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .module-play {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    gap: 8px;
    width: 96px;
    min-height: 32px;
  }
  .module-time {
    color: var(--text-secondary);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .module-volume {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-left: auto;
    color: var(--text-secondary);
  }
  .module-player input {
    display: block;
    width: 100%;
    height: 16px;
    margin: 0;
    padding: 0;
    background: transparent;
    accent-color: var(--focus);
  }
  .module-volume input {
    width: 96px;
  }
  .module-position {
    color: var(--text-muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .module-notice {
    margin-top: 12px;
    color: var(--warning-text);
    font-size: 13px;
  }
  h3 {
    margin: 24px 0 12px;
    color: #f0f4fb;
    font-size: 20px;
    overflow-wrap: anywhere;
  }
  /* The app's section heading style (see .dialog-body h3). */
  h4 {
    margin: 24px 0 8px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 650;
    letter-spacing: 1px;
    text-transform: uppercase;
  }
  .module-details {
    display: grid;
    grid-template-columns: max-content 1fr;
    align-items: baseline;
    gap: 4px 16px;
    margin: 0;
    font-size: 14px;
  }
  .module-details dt {
    margin: 0;
    color: var(--text-muted);
  }
  .module-details dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .module-text {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 13px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .module-names {
    padding: 0;
    list-style: none;
  }
  .module-names li {
    min-height: 1.5em;
  }
  .module-names span {
    display: inline-block;
    width: 4ch;
    color: var(--text-muted);
  }
</style>
