<!-- The frame of every dialog: title, scrolling body, and a footer that is
     always visible with messages on the left and buttons on the right. -->
<script lang="ts">
  import { onMount, tick, type Snippet } from 'svelte';

  let {
    title,
    subtitle,
    size = 'sm',
    class: className = '',
    error = '',
    status = '',
    onsubmit,
    onclose,
    actions,
    children,
  }: {
    title: string;
    subtitle?: string;
    /** 480, 600 or 760 px wide. */
    size?: 'sm' | 'md' | 'lg';
    class?: string;
    error?: string;
    status?: string;
    /** Makes the dialog a form, so Enter in a field submits it. */
    onsubmit?: () => void;
    /** Esc. The caller closes the dialog by removing it, or keeps it open. */
    onclose: () => void;
    actions: Snippet;
    children: Snippet;
  } = $props();
  const id = $props.id();
  let dialog = $state<HTMLDialogElement>();

  // Focus: the element marked data-autofocus, else the first field, else the
  // first button, which is the one that changes nothing.
  onMount(() => {
    dialog!.showModal();
    const target =
      dialog!.querySelector<HTMLElement>('[data-autofocus]') ??
      dialog!.querySelector<HTMLElement>(
        '.dialog-body :is(input, select):not(:disabled)',
      ) ??
      dialog!.querySelector<HTMLElement>('.dialog-actions button');
    target?.focus();
    // After the caller has filled in the first value.
    void tick().then(() => {
      if (
        target instanceof HTMLInputElement &&
        document.activeElement === target
      )
        target.select();
    });
  });

  // Chromium closes a dialog on a second Esc without asking. The app must
  // not be left with a dialog that is open for it but not on the screen.
  async function closedByBrowser() {
    onclose();
    await tick();
    if (dialog?.isConnected && !dialog.open) dialog.showModal();
  }
</script>

{#snippet frame()}
  <header class="dialog-header">
    <h2 id={`${id}-title`}>{title}</h2>
    {#if subtitle}<p>{subtitle}</p>{/if}
  </header>
  <div class="dialog-body">{@render children()}</div>
  <footer class="dialog-footer">
    <span class="dialog-status" role="status">{status}</span>
    {#if error}<span class="dialog-status danger-text" role="alert"
        >{error}</span
      >{/if}
    <div class="dialog-actions">{@render actions()}</div>
  </footer>
{/snippet}

<dialog
  class={['dialog', `dialog-${size}`, className]}
  aria-labelledby={`${id}-title`}
  bind:this={dialog}
  oncancel={(event) => {
    event.preventDefault();
    onclose();
  }}
  onclose={closedByBrowser}
>
  {#if onsubmit}
    <form
      class="dialog-frame"
      onsubmit={(event) => {
        event.preventDefault();
        onsubmit();
      }}
    >
      {@render frame()}
    </form>
  {:else}
    <div class="dialog-frame">{@render frame()}</div>
  {/if}
</dialog>
