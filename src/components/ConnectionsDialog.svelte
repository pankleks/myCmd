<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import Dialog from './Dialog.svelte';
  import { api, errorMessage } from '../filesystem/api';
  import { preferences, scheduleSave } from '../state/preferences.svelte';
  import type {
    SftpConnectRequest,
    SftpConnectResult,
    SftpProfile,
  } from '../filesystem/types';

  let {
    initialId,
    onconnected,
    ondisconnected,
    onclose,
  }: {
    initialId?: string;
    onconnected: (
      connection: Extract<SftpConnectResult, { status: 'connected' }>,
    ) => Promise<void>;
    ondisconnected: (id: string) => Promise<void>;
    onclose: () => void;
  } = $props();
  let backButton = $state<HTMLButtonElement>();
  let submitButton = $state<HTMLButtonElement>();
  let selected = $state('');
  let id = $state<string>(crypto.randomUUID());
  let name = $state('');
  let host = $state('');
  let port = $state(22);
  let username = $state('');
  let directory = $state('');
  let keyPath = $state('');
  let auth = $state<SftpConnectRequest['auth']>('agent');
  let password = $state('');
  let passphrase = $state('');
  let remember = $state(true);
  let activity = $state<'connect' | 'disconnect'>();
  let busy = $derived(!!activity);
  let fingerprint = $state('');
  let knownServer = $state(false);
  let error = $state('');
  let disposed = false;
  let attempt: string | undefined;

  function select(value: string) {
    selected = value;
    const profile = preferences.sftpProfiles.find(
      (profile) => profile.id === value,
    );
    id = profile?.id ?? crypto.randomUUID();
    name = profile?.name ?? '';
    host = profile?.host ?? '';
    port = profile?.port ?? 22;
    username = profile?.username ?? '';
    directory = profile?.directory ?? '';
    keyPath = profile?.keyPath ?? '';
    auth = profile?.auth ?? (keyPath ? 'key' : 'agent');
    password = '';
    passphrase = '';
    fingerprint = '';
    error = '';
  }
  onMount(() => {
    select(initialId ?? '');
  });
  // Enter pressed twice on Connect must not trust a key nobody has read.
  $effect(() => {
    if (fingerprint && !busy) backButton?.focus();
  });
  async function back() {
    fingerprint = '';
    error = '';
    await tick();
    submitButton?.focus();
  }
  onDestroy(() => {
    disposed = true;
    attempt = undefined;
    password = '';
    passphrase = '';
  });

  async function connect(trust = false) {
    if (busy) return;
    activity = 'connect';
    const current = (attempt = crypto.randomUUID());
    error = '';
    const profile: SftpProfile = {
      id,
      name: name.trim(),
      host: host.trim(),
      port,
      username: username.trim(),
      directory: directory.trim(),
      keyPath: keyPath.trim() || null,
      auth,
    };
    try {
      const result = await api.connectSftp({
        profile,
        auth,
        password: auth === 'password' ? password : undefined,
        passphrase: auth === 'key' ? passphrase : undefined,
        trustFingerprint: trust ? fingerprint : undefined,
        attempt: current,
      });
      if (attempt !== current) return;
      if (result.status === 'hostKey') {
        fingerprint = result.fingerprint;
        knownServer = !!result.known;
        return;
      }
      password = '';
      passphrase = '';
      fingerprint = '';
      if (remember) {
        preferences.sftpProfiles = [
          ...preferences.sftpProfiles.filter((saved) => saved.id !== id),
          profile,
        ];
        scheduleSave();
      }
      await onconnected(result);
    } catch (cause) {
      if (attempt === current) error = errorMessage(cause);
    } finally {
      if (attempt === current) activity = undefined;
    }
  }
  /** Cancel and Esc: while connecting they stop only the attempt. */
  async function cancel() {
    if (activity === 'disconnect') return;
    if (activity !== 'connect') {
      onclose();
      return;
    }
    void api.cancelSftpConnect(attempt!).catch(() => {});
    attempt = undefined;
    activity = undefined;
    await tick();
    if (!fingerprint) submitButton?.focus();
  }
  // Removes the saved details only; an open connection stays open.
  function forget() {
    if (!selected || busy) return;
    preferences.sftpProfiles = preferences.sftpProfiles.filter(
      (profile) => profile.id !== selected,
    );
    scheduleSave();
    select('');
  }
  async function disconnect() {
    if (!selected || busy) return;
    activity = 'disconnect';
    error = '';
    try {
      await api.disconnectSftp(selected);
      if (!disposed) await ondisconnected(selected);
    } catch (cause) {
      if (!disposed) error = errorMessage(cause);
    } finally {
      if (!disposed) activity = undefined;
    }
  }
</script>

<Dialog
  title={fingerprint ? 'Unknown server host key' : 'SFTP connections'}
  size="md"
  {error}
  status={activity === 'connect'
    ? 'Connecting… A network request times out after 15 seconds.'
    : activity === 'disconnect'
      ? 'Disconnecting…'
      : ''}
  onsubmit={() => void connect(!!fingerprint)}
  onclose={cancel}
>
  {#if fingerprint}
    <p>
      The key offered by {host.trim()}:{port} is not known. Verify this fingerprint
      with the server administrator before trusting the server:
    </p>
    <p class="path">{fingerprint}</p>
    {#if knownServer}<p class="danger-text">
        This server is already known by a different type of key, which it did
        not offer now. It may have been reinstalled, or someone may be
        intercepting the connection.
      </p>{/if}
  {:else}
    <fieldset disabled={busy}>
      <label
        >Saved connection<select
          value={selected}
          onchange={(event) => select(event.currentTarget.value)}
        >
          <option value="">New connection</option>
          {#each preferences.sftpProfiles as profile}<option value={profile.id}
              >{profile.name}</option
            >{/each}
        </select></label
      >
      <label
        >Name<input
          bind:value={name}
          required
          maxlength="200"
          autocomplete="off"
        /></label
      >
      <div class="host-row field-row">
        <label
          >Host<input
            bind:value={host}
            required
            spellcheck="false"
            autocomplete="off"
          /></label
        >
        <label
          >Port<input
            type="number"
            bind:value={port}
            required
            min="1"
            max="65535"
          /></label
        >
      </div>
      <label
        >Username<input
          bind:value={username}
          required
          autocomplete="off"
          spellcheck="false"
        /></label
      >
      <label
        >Starting folder<input
          bind:value={directory}
          class="path"
          placeholder="Server home folder"
          autocomplete="off"
          spellcheck="false"
        /></label
      >
      <label
        >Authentication<select bind:value={auth}>
          <option value="agent">SSH agent</option><option value="key"
            >Private key file</option
          ><option value="password">Password</option>
        </select></label
      >
      {#if auth === 'key'}
        <label
          >Private key path<input
            bind:value={keyPath}
            class="path"
            required
            autocomplete="off"
            spellcheck="false"
          /></label
        >
        <label
          >Key passphrase<input
            type="password"
            bind:value={passphrase}
            autocomplete="off"
          /></label
        >
      {:else if auth === 'password'}
        <label
          >Password<input
            type="password"
            bind:value={password}
            required
            autocomplete="off"
          /></label
        >
      {/if}
      <label class="check-label"
        ><input type="checkbox" bind:checked={remember} /> Remember connection details
        (never passwords or passphrases)</label
      >
    </fieldset>
    <p class="hint">
      Uses SSH host keys from ~/.ssh/known_hosts and keys trusted in myCmd. SSH
      config aliases, ProxyJump, and automatic key-file discovery are not
      applied; enter the resolved host, user, and key path.
    </p>
  {/if}
  {#snippet actions()}
    {#if fingerprint}<button
        type="button"
        bind:this={backButton}
        onclick={busy ? cancel : back}>{busy ? 'Cancel' : 'Back'}</button
      >{:else}{#if selected}<button
          type="button"
          class="forget"
          disabled={busy}
          title="Remove the saved connection details"
          onclick={forget}>Forget</button
        ><button type="button" disabled={busy} onclick={disconnect}
          >Disconnect</button
        >{/if}
      <button
        type="button"
        disabled={activity === 'disconnect'}
        onclick={cancel}>Cancel</button
      >{/if}
    <button
      type="submit"
      class="primary"
      disabled={busy}
      bind:this={submitButton}
      >{fingerprint ? 'Trust and connect' : 'Connect'}</button
    >
  {/snippet}
</Dialog>

<style>
  .host-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 90px;
    gap: 12px;
  }
  .host-row label {
    margin-top: 0;
  }
  /* Keep Forget away from Connect: it sits on the left of the action row. */
  .forget {
    margin-right: auto;
  }
</style>
