<script lang="ts">
  import { onMount } from 'svelte';
  import Dialog from './Dialog.svelte';
  import FolderPicker from './FolderPicker.svelte';
  import type { Root } from '../filesystem/types';
  let {
    folder,
    roots,
    onsubmit,
    onclose,
  }: {
    folder: string;
    roots: Root[];
    onsubmit: (folder: string, pattern: string, text?: string) => void;
    onclose: () => void;
  } = $props();
  let root = $state('');
  let pattern = $state('*.*');
  let searchContent = $state(false);
  let searchText = $state('');
  onMount(() => {
    root = folder;
  });
</script>

<Dialog
  title="Search files and folders"
  {onclose}
  onsubmit={() => {
    if (searchContent && !searchText) return;
    onsubmit(root, pattern, searchContent ? searchText : undefined);
  }}
>
  <label
    >Glob pattern<input
      bind:value={pattern}
      required
      autocomplete="off"
      spellcheck="false"
    /></label
  >
  <div class="field">
    <span>Search folder</span>
    <FolderPicker
      bind:value={root}
      path={folder}
      label={folder}
      {roots}
      id="search-folder-picker"
      ariaLabel="Search folder"
      required
      onchoose={(path) => {
        root = path;
      }}
    />
  </div>
  <label class="check-label">
    <input type="checkbox" bind:checked={searchContent} />
    Search text inside files
  </label>
  <label>
    Text to find
    <input
      bind:value={searchText}
      disabled={!searchContent}
      required={searchContent}
      placeholder="Enter text to find…"
      autocomplete="off"
      spellcheck="false"
      aria-describedby="content-search-hint"
    />
  </label>
  <p id="content-search-hint" class="hint">
    Literal, case-insensitive text search. Searches textual files matching the
    glob pattern; binary files are skipped.
  </p>
  <p class="hint">
    {searchContent
      ? 'Searches recursively and returns files containing the text.'
      : 'Searches names recursively, including folders.'}
    Archives and folder links are not traversed.
  </p>
  {#snippet actions()}
    <button type="button" onclick={onclose}>Cancel</button><button
      type="submit"
      class="primary">Search</button
    >
  {/snippet}
</Dialog>

<style>
  .field :global(input) {
    font-family: var(--font-mono);
    font-size: 13px;
  }
  /* Short enough to open inside the dialog without scrolling it far. */
  .field :global(.location-menu) {
    max-height: min(200px, 30vh);
  }
</style>
