<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { convertFileSrc } from '@tauri-apps/api/core';
  import { api, errorMessage } from '../filesystem/api';
  import { isLocalPath } from '../filesystem/providers';

  let {
    path,
    name,
    autoplay = false,
    autofocus = false,
    onerror,
  }: {
    path: string;
    name: string;
    autoplay?: boolean;
    autofocus?: boolean;
    onerror: (message: string) => void;
  } = $props();

  let video = $state<HTMLVideoElement>();
  let src = $state('');

  onMount(() => {
    let disposed = false;
    void (async () => {
      if (!isLocalPath(path))
        return onerror('Videos can only be played from local folders.');
      try {
        const token = await api.openMedia(path);
        if (disposed) return;
        src = convertFileSrc(token, 'media');
        await tick();
        if (!disposed && autofocus) video?.focus({ preventScroll: true });
      } catch (cause) {
        if (!disposed) onerror(errorMessage(cause));
      }
    })();
    return () => {
      disposed = true;
      // A removed element can keep playing (and loading) until it is reset.
      if (video) {
        video.pause();
        video.removeAttribute('src');
        video.load();
      }
    };
  });

  function failed() {
    const code = video?.error?.code;
    onerror(
      code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED ||
        code === MediaError.MEDIA_ERR_DECODE
        ? 'This video format or codec cannot be played here.'
        : `This video could not be played${video?.error?.message ? `: ${video.error.message}` : ''}.`,
    );
  }

  function keydown(event: KeyboardEvent) {
    if (!video || event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === ' ' || event.key === 'k') {
      if (video.paused) void video.play();
      else video.pause();
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      video.currentTime += event.key === 'ArrowLeft' ? -5 : 5;
    } else if (event.key === 'm') video.muted = !video.muted;
    else return;
    event.preventDefault();
    event.stopPropagation();
  }
</script>

<div class="video-preview">
  {#if src}
    <!-- svelte-ignore a11y_media_has_caption (local files have no caption track) -->
    <video
      bind:this={video}
      {src}
      {autoplay}
      controls
      preload="metadata"
      tabindex="0"
      aria-label={`Video ${name}`}
      title="Space: play/pause, Left/Right: 5 s back/forward, M: mute"
      onerror={failed}
      onkeydown={keydown}
    ></video>
  {/if}
</div>
