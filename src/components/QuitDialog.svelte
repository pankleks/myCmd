<script lang="ts">
  import Dialog from './Dialog.svelte';

  let {
    quitting,
    onquit,
    onclose,
  }: {
    /** The operation is being stopped; the app closes by itself after that. */
    quitting: boolean;
    onquit: () => void;
    onclose: () => void;
  } = $props();
</script>

<Dialog
  title="Quit myCmd?"
  status={quitting ? 'Stopping the operation…' : ''}
  onclose={() => {
    if (!quitting) onclose();
  }}
>
  <p>
    A file operation is still running. Items that are done stay as they are; the
    rest will not be processed.
  </p>
  {#snippet actions()}
    <button type="button" disabled={quitting} onclick={onclose}
      >Keep running</button
    ><button
      type="button"
      class="danger"
      data-quit
      disabled={quitting}
      onclick={onquit}>Stop and quit</button
    >
  {/snippet}
</Dialog>
