<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { FileEntry } from '../filesystem/types';
  import type { FileOperation } from '../operations/types';
  import { plural, trashName } from '../utils/format';
  import { isLocalPath, parseLocation } from '../filesystem/providers';
  import { preferences, scheduleSave } from '../state/preferences.svelte';
  import {
    countDeleteEntries,
    type DeleteCounts,
  } from '../filesystem/deleteCounts';
  export type Action =
    | 'copy'
    | 'move'
    | 'compress'
    | 'rename'
    | 'createDirectory'
    | 'createFile'
    | 'delete';
  let {
    action,
    entries,
    parent,
    destination,
    permanent,
    value: initialValue,
    error,
    onsubmit,
    onclose,
  }: {
    action: Action;
    entries: FileEntry[];
    parent: string;
    destination: string;
    permanent: boolean;
    /** The name typed before a failed attempt. */
    value?: string;
    error?: string;
    onsubmit: (operation: FileOperation) => void;
    onclose: () => void;
  } = $props();
  const labels = {
    copy: 'Copy',
    move: 'Move',
    compress: 'Compress to ZIP',
    rename: 'Rename',
    createDirectory: 'New folder',
    createFile: 'New file and edit',
  };
  let title = $derived(
    action === 'delete'
      ? permanent
        ? 'Delete permanently'
        : `Move to ${trashName}`
      : labels[action],
  );
  let value = $state('');
  let archiveName = $state('');
  let compressionLevel = $state(preferences.compressionLevel);
  let dialog: HTMLDialogElement;
  let counts = $state<DeleteCounts>();
  let countFailed = $state(false);
  onMount(() => {
    value =
      initialValue ??
      (action === 'copy' || action === 'move' || action === 'compress'
        ? destination
        : action === 'rename'
          ? entries[0].name
          : action === 'createDirectory' && entries[0]?.type === 'directory'
            ? entries[0].name
            : '');
    archiveName = `${entries.length === 1 ? entries[0].name : 'Archive'}.zip`;
    if (action === 'copy') {
      const target = parseLocation(destination);
      if (target.kind === 'sftp') value = target.path;
    }
    dialog.showModal();
    void tick().then(() => {
      // Enter confirms a delete that can be undone; a permanent one keeps the
      // browser's default focus on Cancel.
      if (action === 'delete' && !permanent)
        dialog?.querySelector<HTMLElement>('[type="submit"]')?.focus();
      const input = dialog?.querySelector('input');
      if (!input) return;
      // Rename selects the base name only, as file managers do.
      const dot = value.lastIndexOf('.');
      if (action === 'rename' && entries[0]?.type !== 'directory' && dot > 0)
        input.setSelectionRange(0, dot);
      else input.select();
    });
    let disposed = false;
    if (action === 'delete') {
      void countDeleteEntries(entries, () => disposed)
        .then((result) => {
          if (!disposed) counts = result;
        })
        .catch(() => {
          if (!disposed) countFailed = true;
        });
    }
    return () => {
      disposed = true;
    };
  });
  function submit() {
    const paths = entries.map((e) => e.path);
    const operation: FileOperation =
      action === 'compress'
        ? {
            type: action,
            sources: paths,
            destination: value,
            name: archiveName,
            compressionLevel,
          }
        : action === 'copy' || action === 'move'
          ? { type: action, sources: paths, destination: value }
          : action === 'rename'
            ? { type: action, path: paths[0], name: value }
            : action === 'createDirectory' || action === 'createFile'
              ? { type: action, parent, name: value }
              : { type: 'delete', sources: paths, permanent };
    if (action === 'compress') {
      preferences.compressionLevel = compressionLevel;
      scheduleSave();
    }
    onsubmit(operation);
  }
</script>

<dialog
  aria-labelledby="operation-title"
  bind:this={dialog}
  oncancel={(e) => {
    e.preventDefault();
    onclose();
  }}
>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      submit();
    }}
  >
    <h2 id="operation-title">{title}</h2>
    {#if action === 'delete'}
      <p>
        {permanent ? 'Delete' : 'Move'}
        {plural(entries.length, 'item')}
        {permanent ? 'permanently?' : `to the ${trashName}?`}
      </p>
      <!-- Name what is deleted: selected items may be scrolled out of view. -->
      <ul class="delete-names">
        {#each entries.slice(0, 10) as entry (entry.path)}<li>
            {entry.name}
          </li>{/each}
        {#if entries.length > 10}<li>…and {entries.length - 10} more</li>{/if}
      </ul>
      <p>
        {#if counts}{plural(counts.folders, 'folder')}, {plural(
            counts.files,
            'file or link',
            'files or links',
          )} (including all children).
        {:else if countFailed}Unable to count all contents.
        {:else}Counting contents…{/if}
      </p>
      {#if permanent}
        <p class="danger-text">
          Folders and all their contents will be deleted. This cannot be undone.
        </p>
        {#if parseLocation(parent).kind === 'archive'}<p>
            The archive will be rewritten. Deleted entries do not go to the
            {trashName}.
          </p>{/if}
      {:else}
        <p>You can restore them from the {trashName}.</p>
      {/if}
      {#if counts?.skipped}<p class="danger-text">
          Count is incomplete: {counts.skipped} entries could not be read.
        </p>{/if}
    {:else}
      {#if action !== 'createDirectory' && action !== 'createFile'}<p>
          {entries.length === 1
            ? entries[0].name
            : `${entries.length} selected items`}
        </p>{/if}
      {#if action === 'compress'}
        <p>Symbolic links are skipped.</p>
        <label
          >Archive name<input
            bind:value={archiveName}
            required
            spellcheck="false"
          /></label
        >
      {/if}
      <label
        >{action === 'copy' || action === 'move'
          ? entries.length === 1 &&
            isLocalPath(parent) &&
            entries[0].type !== 'directory'
            ? 'Destination folder or filename'
            : 'Destination folder'
          : action === 'compress'
            ? 'Destination folder'
            : 'Name'}<input bind:value required spellcheck="false" /></label
      >
      {#if action === 'compress'}
        <label
          >Compression<select bind:value={compressionLevel}>
            <option value={1}>Fast</option>
            <option value={6}>Balanced</option>
            <option value={9}>Smallest</option>
          </select></label
        >
      {/if}
    {/if}
    {#if error}<p class="danger-text" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      <button type="button" onclick={onclose}>Cancel</button><button
        class:danger={action === 'delete' && permanent}
        class="primary"
        type="submit">{title}</button
      >
    </div>
  </form>
</dialog>
