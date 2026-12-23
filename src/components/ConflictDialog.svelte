<script lang="ts">
  import Dialog from './Dialog.svelte';
  import type { Conflict, Resolution } from '../operations/types';
  import { errorMessage } from '../filesystem/api';
  import { bytes, date } from '../utils/format';
  let {
    conflict,
    onresolve,
  }: {
    conflict: Conflict;
    onresolve: (resolution: Resolution) => Promise<void>;
  } = $props();
  let applyToAll = $state(false);
  let name = $state('');
  let submitting = $state(false);
  let error = $state('');
  async function resolve(action: Resolution['action']) {
    if (submitting) return;
    submitting = true;
    error = '';
    try {
      await onresolve({
        action,
        applyToAll,
        name: action === 'rename' && name ? name : undefined,
      });
    } catch (e) {
      error = errorMessage(e);
    } finally {
      submitting = false;
    }
  }
</script>

<!-- Enter renames: it keeps both items, so it is the safe default. -->
<Dialog
  title="Item already exists"
  {error}
  onsubmit={() => void resolve('rename')}
  onclose={() => void resolve('cancel')}
>
  <p class="path">{conflict.destination.path}</p>
  {#if conflict.sameOperation}<p class="danger-text">
      This operation has just written this item. Overwriting replaces it with
      the next item of the same name.
    </p>{/if}
  <dl>
    <dt>Source</dt>
    <dd>
      {bytes(conflict.source.size)} · {date(conflict.source.modified)} · {conflict
        .source.type}
    </dd>
    <dt>Destination</dt>
    <dd>
      {bytes(conflict.destination.size)} · {date(conflict.destination.modified)} ·
      {conflict.destination.type}
    </dd>
  </dl>
  <label
    >New name (leave blank for an automatic name)<input
      bind:value={name}
      spellcheck="false"
    /></label
  >
  <label class="check-label"
    ><input type="checkbox" bind:checked={applyToAll} /> Do the same for all remaining
    conflicts (renames get automatic names)</label
  >
  {#snippet actions()}
    <button
      type="button"
      disabled={submitting}
      onclick={() => resolve('cancel')}>Cancel operation</button
    ><button
      type="button"
      data-conflict-action="skip"
      disabled={submitting}
      onclick={() => resolve('skip')}>Skip</button
    ><button
      type="button"
      class="danger"
      disabled={submitting}
      onclick={() => resolve('overwrite')}>Overwrite</button
    ><button type="submit" class="primary" disabled={submitting}>Rename</button>
  {/snippet}
</Dialog>
