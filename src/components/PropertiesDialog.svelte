<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import Dialog from './Dialog.svelte';
  import { api, errorMessage } from '../filesystem/api';
  import type { FileProperties } from '../filesystem/types';
  import { bytes, date } from '../utils/format';
  import { displayPath } from '../utils/paths';

  let {
    path,
    onclose,
    onapplied,
  }: {
    path: string;
    onclose: () => void;
    onapplied: () => Promise<void>;
  } = $props();
  let info = $state<FileProperties>();
  let loading = $state(true);
  let saving = $state(false);
  let sizing = $state(false);
  let size = $state<number>();
  let mode = $state(0);
  let readOnly = $state(false);
  let error = $state('');
  let notice = $state('');
  let disposed = false;
  let sizingId: string | undefined;
  const subjects = [
    ['Owner', 6],
    ['Group', 3],
    ['Others', 0],
  ] as const;
  const permissions = [
    ['Read', 4],
    ['Write', 2],
    ['Execute', 1],
  ] as const;
  let dirty = $derived(
    info &&
      info.type !== 'symlink' &&
      (info.mode != null ? mode !== info.mode : readOnly !== info.readOnly),
  );

  function update(properties: FileProperties) {
    info = properties;
    mode = properties.mode ?? 0;
    readOnly = properties.readOnly;
  }
  onMount(() => {
    void api
      .properties(path)
      .then((properties) => {
        if (!disposed) update(properties);
      })
      .catch((cause) => {
        if (!disposed) error = errorMessage(cause);
      })
      .finally(() => {
        if (!disposed) loading = false;
      });
  });
  onDestroy(() => {
    disposed = true;
    if (sizingId) void api.cancelDirectorySizing([sizingId]).catch(() => {});
  });
  async function calculateSize() {
    if (!info || info.type !== 'directory' || sizing) return;
    sizing = true;
    error = '';
    sizingId = crypto.randomUUID();
    try {
      const result = await api.measureDirectory(info.path, sizingId);
      if (!disposed) size = result;
    } catch (cause) {
      if (!disposed) error = errorMessage(cause);
    } finally {
      sizingId = undefined;
      if (!disposed) sizing = false;
    }
  }
  async function copyPath() {
    error = '';
    try {
      await api.copyText(displayPath(info?.path ?? path));
      if (!disposed) notice = 'Path copied.';
    } catch (cause) {
      if (!disposed) error = errorMessage(cause);
    }
  }
  async function apply() {
    if (!info || !dirty || saving) return;
    saving = true;
    error = '';
    notice = '';
    try {
      const properties = await api.setPermissions(
        info.path,
        info.mode != null ? { mode } : { readOnly },
      );
      if (disposed) return;
      update(properties);
      notice = 'Permissions updated.';
      await onapplied();
    } catch (cause) {
      if (!disposed) error = errorMessage(cause);
    } finally {
      if (!disposed) saving = false;
    }
  }
</script>

<Dialog
  title="Properties"
  size="md"
  class="properties-dialog"
  {error}
  status={loading ? 'Loading properties…' : notice}
  onclose={() => {
    if (!saving) onclose();
  }}
>
  {#if info}
    <dl>
      <dt>Name</dt>
      <dd>{info.name}</dd>
      <dt>Type</dt>
      <dd>
        {info.type === 'directory'
          ? 'Folder'
          : info.type === 'symlink'
            ? 'Symbolic link'
            : 'File'}
      </dd>
      <dt>Full path</dt>
      <dd>
        <span class="path">{displayPath(info.path)}</span>
        <button type="button" onclick={copyPath}>Copy path</button>
      </dd>
      <dt>Size</dt>
      <dd>
        {#if info.type === 'directory'}
          {size == null
            ? 'Not calculated'
            : `${bytes(size)} (${size.toLocaleString()} bytes)`}
          <button
            type="button"
            disabled={sizing || saving}
            onclick={calculateSize}
            >{sizing ? 'Calculating…' : 'Calculate size'}</button
          >
        {:else}{bytes(info.size)} ({info.size.toLocaleString()} bytes){/if}
      </dd>
      <dt>Modified</dt>
      <dd>{date(info.modified)}</dd>
      {#if info.linkTarget != null}
        <dt>Link target</dt>
        <dd class="path">{displayPath(info.linkTarget)}</dd>
        <dt>Target status</dt>
        <dd>
          {info.linkExists === true
            ? 'Resolves'
            : info.linkExists === false
              ? 'Missing target'
              : 'Unable to resolve target'}
        </dd>
      {/if}
      {#if info.owner != null}<dt>Owner</dt>
        <dd>{info.owner}</dd>{/if}
      {#if info.group != null}<dt>Group</dt>
        <dd>{info.group}</dd>{/if}
    </dl>
    <section aria-labelledby="properties-permissions">
      <h3 id="properties-permissions">Permissions</h3>
      <fieldset disabled={saving || info.type === 'symlink'}>
        {#if info.mode != null}
          <table>
            <thead
              ><tr
                ><th scope="col">Applies to</th
                >{#each permissions as [label]}<th scope="col">{label}</th
                  >{/each}</tr
              ></thead
            >
            <tbody
              >{#each subjects as [subject, shift]}<tr>
                  <th scope="row">{subject}</th>
                  {#each permissions as [label, bit]}
                    <td
                      ><input
                        type="checkbox"
                        aria-label={`${subject} ${label.toLowerCase()}`}
                        checked={(mode & (bit << shift)) !== 0}
                        onchange={(event) => {
                          const mask = bit << shift;
                          mode = event.currentTarget.checked
                            ? mode | mask
                            : mode & ~mask;
                        }}
                      /></td
                    >
                  {/each}
                </tr>{/each}</tbody
            >
          </table>
        {:else}
          <label class="check-label"
            ><input type="checkbox" bind:checked={readOnly} /> Read-only</label
          >
        {/if}
      </fieldset>
      <p class="hint">
        {info.type === 'symlink'
          ? 'Symbolic link permissions cannot be edited. Targets are not modified.'
          : 'Changes apply only to this item, not its contents.'}
      </p>
    </section>
  {/if}
  {#snippet actions()}
    <button type="button" disabled={saving} onclick={onclose}>Close</button>
    <button
      type="button"
      class="primary"
      disabled={!dirty || saving}
      onclick={apply}>{saving ? 'Applying…' : 'Apply'}</button
    >
  {/snippet}
</Dialog>

<style>
  dd button {
    margin-left: 8px;
  }
  table {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
    text-align: center;
  }
  th {
    font-weight: normal;
  }
  th,
  td {
    padding: 6px 0;
    vertical-align: middle;
  }
  th:first-child {
    text-align: left;
  }
  td input {
    vertical-align: middle;
  }
</style>
