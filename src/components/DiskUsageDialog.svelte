<script lang="ts" module>
  import type { DiskAnalysis } from '../filesystem/types';

  // Outlives the dialog: the user goes to a panel, deletes, and comes back to
  // the same list without another analysis.
  let last = $state.raw<{ path: string; at: number; result: DiskAnalysis }>();
</script>

<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import Dialog from './Dialog.svelte';
  import StatusCard from './StatusCard.svelte';
  import { api, errorMessage } from '../filesystem/api';
  import type {
    DiskItem,
    DiskItemKind,
    DiskSpace,
    Root,
  } from '../filesystem/types';
  import { bytes, date, plural } from '../utils/format';
  import { displayPath, splitPath } from '../utils/paths';

  let {
    roots,
    onshow,
    onshowall,
    onclose,
  }: {
    roots: Root[];
    /** Shows the item in a panel; the caller closes the dialog. */
    onshow: (item: DiskItem) => void;
    /** Lists all these items in a panel; the caller closes the dialog. */
    onshowall: (root: string, kind: DiskItemKind, items: DiskItem[]) => void;
    onclose: () => void;
  } = $props();
  let spaces = $state<Record<string, DiskSpace | 'unavailable'>>({});
  // Virtual mounts such as gvfs have no size of their own.
  let disks = $derived(
    roots.filter((root) => {
      const space = spaces[root.path];
      return (
        root.type !== 'home' && !(typeof space === 'object' && !space.total)
      );
    }),
  );
  let kind = $state<DiskItemKind>('folders');
  let running = $state<{ path: string; id: string }>();
  let progress = $state({ files: 0, size: 0 });
  let stopping = $state(false);
  let error = $state('');
  let list = $state<HTMLElement>();
  let disposed = false;

  onMount(() => {
    // One by one, so an unreachable network disk does not hold up the others.
    for (const { path } of disks)
      api
        .diskSpace(path)
        .then((space) => (spaces[path] = space))
        .catch(() => (spaces[path] = 'unavailable'));
  });
  onDestroy(() => {
    disposed = true;
    if (running) void api.cancelDirectorySizing([running.id]).catch(() => {});
  });

  async function analyze(path: string) {
    const id = crypto.randomUUID();
    running = { path, id };
    progress = { files: 0, size: 0 };
    stopping = false;
    error = '';
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<{
        requestId: string;
        files: number;
        size: number;
      }>('disk-analysis-progress', ({ payload }) => {
        if (payload.requestId === id) progress = payload;
      });
      if (disposed) return;
      const result = await api.analyzeDisk(path, id);
      last = { path, at: Date.now() / 1000, result };
    } catch (cause) {
      if ((cause as { code?: string })?.code !== 'cancelled')
        error = errorMessage(cause);
    } finally {
      unlisten?.();
      running = undefined;
    }
    await tick();
    list?.querySelector('button')?.focus();
  }
  async function stop() {
    stopping = true;
    try {
      await api.cancelDirectorySizing([running!.id]);
    } catch (cause) {
      stopping = false;
      error = errorMessage(cause);
    }
  }
  function moveFocus(event: KeyboardEvent) {
    const row = event.target as HTMLElement;
    const next =
      event.key === 'ArrowDown'
        ? row.nextElementSibling
        : event.key === 'ArrowUp'
          ? row.previousElementSibling
          : undefined;
    if (next === undefined) return;
    event.preventDefault();
    (next as HTMLElement | null)?.focus();
  }
  const usedText = (path: string) => {
    const space = spaces[path];
    return typeof space === 'object' ? ` of ${bytes(space.used)} used` : '';
  };
</script>

<Dialog title="Disk usage" size="lg" class="disk-usage" {error} {onclose}>
  <table>
    <thead>
      <tr>
        <th scope="col">Disk</th>
        <th scope="col">Used</th>
        <th scope="col" class="number">Size</th>
        <th scope="col" class="number">Free</th>
        <td></td>
      </tr>
    </thead>
    <tbody>
      {#each disks as disk, index (disk.path)}
        {@const space = spaces[disk.path]}
        <tr>
          <th scope="row" class="path">{displayPath(disk.name)}</th>
          {#if typeof space === 'object'}
            {@const percent = Math.round((space.used / space.total) * 100)}
            <td>
              <div class="used">
                <meter
                  min="0"
                  max="100"
                  high="90"
                  optimum="0"
                  value={percent}
                  aria-label={`${disk.name} used`}
                ></meter>
                {bytes(space.used)} ({percent}%)
              </div>
            </td>
            <td class="number">{bytes(space.total)}</td>
            <td class="number">{bytes(space.available)}</td>
          {:else}
            <td colspan="3">{space ? 'Not available' : 'Reading…'}</td>
          {/if}
          <td class="number">
            <button
              type="button"
              disabled={!!running}
              aria-label={`Analyze ${disk.name}`}
              data-autofocus={!last && index === 0 ? '' : undefined}
              onclick={() => void analyze(disk.path)}>Analyze</button
            >
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
  {#if running}
    <StatusCard
      heading={`Analyzing ${displayPath(running.path)}…`}
      detail={`${plural(progress.files, 'file')} · ${bytes(progress.size)}${usedText(running.path)}`}
      action="Stop"
      disabled={stopping}
      onstop={() => void stop()}
    />
  {:else if last}
    <section aria-label={`Largest items on ${displayPath(last.path)}`}>
      <div class="heading">
        <h3>Largest on {displayPath(last.path)}</h3>
        {#if last.result[kind].length}
          {@const { path, result } = last}
          <button
            type="button"
            title={`List all these ${kind} in the active panel`}
            onclick={() => onshowall(path, kind, result[kind])}
            >Open in panel</button
          >
        {/if}
        {#each ['folders', 'files'] as const as value}
          <button
            type="button"
            class:primary={kind === value}
            aria-pressed={kind === value}
            onclick={() => (kind = value)}
            >{value === 'folders' ? 'Folders' : 'Files'}</button
          >
        {/each}
      </div>
      <p class="hint">
        Analyzed {date(last.at)}: {bytes(last.result.size)} in files{usedText(
          last.path,
        )}.
        {#if last.result.skipped}{plural(last.result.skipped, 'item')} could not be
          read, usually for lack of permission.{/if}
        Choose an item to show it in the active panel.
      </p>
      <!-- svelte-ignore a11y_no_static_element_interactions (arrows only move between its buttons) -->
      <div class="items" bind:this={list} onkeydown={moveFocus}>
        {#each last.result[kind] as item, index (item.path)}
          <button
            type="button"
            title={displayPath(item.path)}
            data-autofocus={index === 0 ? '' : undefined}
            onclick={() => onshow(item)}
          >
            <span class="number">{bytes(item.size)}</span>
            <span class="name">{splitPath(item.path)?.name ?? item.path}</span>
            <span class="parent">{displayPath(item.parent)}</span>
          </button>
        {:else}
          <p>Nothing found.</p>
        {/each}
      </div>
    </section>
  {/if}
  {#snippet actions()}
    <button type="button" onclick={onclose}>Close</button>
  {/snippet}
</Dialog>

<style>
  :global(.dialog.dialog-lg.disk-usage) {
    width: 1000px;
  }
  :global(.disk-usage .operation-status) {
    margin-top: 16px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    text-align: left;
  }
  thead th {
    color: var(--text-muted);
    font-size: 12px;
  }
  th {
    font-weight: normal;
    overflow-wrap: anywhere;
  }
  th,
  td {
    padding: 4px 16px 4px 0;
  }
  td:last-child {
    padding-right: 0;
  }
  .number {
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .used {
    display: flex;
    align-items: center;
    gap: 12px;
    white-space: nowrap;
  }
  meter {
    width: 200px;
    height: 16px;
  }
  .heading {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .heading h3 {
    flex: 1;
    margin: 0;
    text-transform: none;
    overflow-wrap: anywhere;
  }
  .items {
    margin-top: 12px;
  }
  .items button {
    display: flex;
    align-items: baseline;
    gap: 16px;
    width: 100%;
    border: 0;
    background: none;
    text-align: left;
  }
  .items button:nth-child(even) {
    background: var(--bg-bar);
  }
  .items button:hover {
    background: var(--hover);
  }
  .items button:focus-visible {
    outline-offset: -2px;
  }
  .items .number {
    flex: 0 0 80px;
  }
  .name,
  .parent {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    flex: 0 1 auto;
    max-width: 50%;
  }
  .parent {
    flex: 1 1 0;
    color: var(--text-muted);
    font: 12px var(--font-mono);
  }
</style>
