<script lang="ts">
  import Dialog from './Dialog.svelte';
  let {
    command,
    title = 'Command failed',
    output,
    onclose,
  }: {
    command?: string;
    title?: string;
    output: string;
    onclose: () => void;
  } = $props();
</script>

<!-- Enter closes; the output itself scrolls with the keyboard after Tab. -->
<Dialog {title} {onclose}>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (long text scrolls with the keyboard) -->
  {#if command}<p class="path">{command}</p>
    <pre class="error-output" tabindex="0">{output}</pre>
  {:else}
    <!-- A message, not program output: plain text, not a monospace block. -->
    <p class="error-message" tabindex="0">{output}</p>
  {/if}
  {#snippet actions()}
    <button type="button" class="primary" onclick={onclose}>Close</button>
  {/snippet}
</Dialog>
