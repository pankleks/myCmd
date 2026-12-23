<!-- Something that is running and can be stopped, above the command line. -->
<script lang="ts">
  import { onMount } from 'svelte';

  let {
    heading,
    detail,
    action,
    disabled = false,
    delay = 0,
    onstop,
  }: {
    heading: string;
    detail?: string;
    /** Label of the button that stops it. */
    action: string;
    disabled?: boolean;
    /** Milliseconds; what ends sooner does not make the panels jump. */
    delay?: number;
    onstop: () => void;
  } = $props();
  // svelte-ignore state_referenced_locally
  let shown = $state(!delay);
  onMount(() => {
    const timer = setTimeout(() => (shown = true), delay);
    return () => clearTimeout(timer);
  });
</script>

{#if shown}<div class="operation-status" role="status">
    <div class="operation-details">
      <div class="operation-heading">
        <span class="operation-indicator" aria-hidden="true"></span>{heading}
      </div>
      {#if detail}<div class="operation-metrics" aria-live="off">
          {detail}
        </div>{/if}
      <progress aria-label={heading}></progress>
    </div>
    <button {disabled} onclick={onstop}>{action}</button>
  </div>{/if}
