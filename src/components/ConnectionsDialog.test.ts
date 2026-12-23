// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import ConnectionsDialog from './ConnectionsDialog.svelte';
import { api } from '../filesystem/api';
import { preferences } from '../state/preferences.svelte';
import type { SftpProfile } from '../filesystem/types';

vi.mock('../filesystem/api', () => ({
  api: {
    connectSftp: vi.fn(),
    cancelSftpConnect: vi.fn(),
    disconnectSftp: vi.fn(),
    saveConfig: vi.fn(),
  },
  errorMessage: (error: Error) => error.message,
}));
const profile: SftpProfile = {
  id: 'b02db8da-ccdc-41bb-8db0-5c7b0e798d7a',
  name: 'Work',
  host: 'server',
  port: 22,
  username: 'user',
  directory: '/data',
  keyPath: null,
};
let component: ReturnType<typeof mount>;
let target: HTMLDivElement;
const connected = vi.fn(async () => {});
const disconnected = vi.fn(async () => {});
const close = vi.fn();

beforeEach(() => {
  vi.resetAllMocks();
  preferences.sftpProfiles = [profile];
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', {
    value: vi.fn(),
    configurable: true,
  });
  target = document.createElement('div');
  document.body.append(target);
  vi.mocked(api.connectSftp).mockResolvedValue({
    status: 'connected',
    id: profile.id,
    path: '/data',
    name: 'Work',
  });
  vi.mocked(api.disconnectSftp).mockResolvedValue(undefined);
  component = mount(ConnectionsDialog, {
    target,
    props: {
      initialId: profile.id,
      onconnected: connected,
      ondisconnected: disconnected,
      onclose: close,
    },
  });
  flushSync();
});
afterEach(async () => {
  await unmount(component);
  target.remove();
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
});
function submit() {
  target
    .querySelector('form')!
    .dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  flushSync();
}
function labelInput(label: string) {
  return [...target.querySelectorAll('label')]
    .find((node) => node.textContent?.startsWith(label))!
    .querySelector('input, select') as HTMLInputElement | HTMLSelectElement;
}
function change(label: string, value: string) {
  const input = labelInput(label);
  input.value = value;
  input.dispatchEvent(
    new Event(input.tagName === 'SELECT' ? 'change' : 'input', {
      bubbles: true,
    }),
  );
  flushSync();
}

it('loads saved details and sends agent authentication without secrets', async () => {
  expect(labelInput('Host').value).toBe('server');
  submit();
  await vi.waitFor(() => expect(connected).toHaveBeenCalledOnce());
  expect(api.connectSftp).toHaveBeenCalledWith({
    profile: { ...profile, auth: 'agent' },
    auth: 'agent',
    password: undefined,
    passphrase: undefined,
    trustFingerprint: undefined,
    attempt: expect.any(String),
  });
});

it('requires explicit host-key confirmation before retrying with trust', async () => {
  vi.mocked(api.connectSftp).mockResolvedValueOnce({
    status: 'hostKey',
    fingerprint: 'SHA256:verified',
  });
  submit();
  await vi.waitFor(() => {
    flushSync();
    expect(target.textContent).toContain('SHA256:verified');
  });
  expect(connected).not.toHaveBeenCalled();
  expect(api.connectSftp).toHaveBeenCalledTimes(1);
  // A second Enter lands on Back, not on Trust, and the form makes room.
  expect(document.activeElement?.textContent).toBe('Back');
  expect(target.querySelector('fieldset')).toBeNull();
  submit();
  await vi.waitFor(() => expect(connected).toHaveBeenCalledOnce());
  expect(api.connectSftp).toHaveBeenLastCalledWith(
    expect.objectContaining({ trustFingerprint: 'SHA256:verified' }),
  );
});

it('returns from an untrusted host key to the filled-in form', async () => {
  vi.mocked(api.connectSftp).mockResolvedValueOnce({
    status: 'hostKey',
    fingerprint: 'SHA256:unknown',
    known: true,
  });
  submit();
  await vi.waitFor(() => {
    flushSync();
    expect(document.activeElement?.textContent).toBe('Back');
  });
  expect(target.textContent).toContain('already known by a different type');
  (document.activeElement as HTMLButtonElement).click();
  flushSync();
  expect(target.textContent).not.toContain('SHA256:unknown');
  expect(labelInput('Host').value).toBe('server');
  expect(api.connectSftp).toHaveBeenCalledTimes(1);
});

it('cancels a connection attempt and ignores its late answer', async () => {
  vi.mocked(api.cancelSftpConnect).mockResolvedValue(undefined);
  let answer!: (result: Awaited<ReturnType<typeof api.connectSftp>>) => void;
  vi.mocked(api.connectSftp).mockReturnValueOnce(
    new Promise((resolve) => (answer = resolve)),
  );
  submit();
  expect(target.textContent).toContain('Connecting…');
  const escape = () =>
    target
      .querySelector('dialog')!
      .dispatchEvent(new Event('cancel', { cancelable: true }));
  escape();
  flushSync();
  const { attempt } = vi.mocked(api.connectSftp).mock.calls[0][0];
  expect(api.cancelSftpConnect).toHaveBeenCalledWith(attempt);
  expect(target.textContent).not.toContain('Connecting…');
  expect(labelInput('Host').matches(':disabled')).toBe(false);
  expect(close).not.toHaveBeenCalled();
  answer({ status: 'connected', id: profile.id, path: '/', name: 'Work' });
  await new Promise((resolve) => setTimeout(resolve));
  expect(connected).not.toHaveBeenCalled();
  escape();
  expect(close).toHaveBeenCalledOnce();
});

it('does not save passwords or passphrases in remembered profiles', async () => {
  change('Authentication', 'password');
  change('Password', 'secret');
  change('Name', 'Changed');
  submit();
  await vi.waitFor(() => expect(connected).toHaveBeenCalledOnce());
  expect(api.connectSftp).toHaveBeenCalledWith(
    expect.objectContaining({ password: 'secret', auth: 'password' }),
  );
  expect(preferences.sftpProfiles).toEqual([
    { ...profile, name: 'Changed', auth: 'password' },
  ]);
  expect(
    target.querySelector<HTMLInputElement>('input[type="password"]')?.value,
  ).toBe('');
});

it('reopens a saved password profile with password authentication', async () => {
  await unmount(component);
  preferences.sftpProfiles = [{ ...profile, auth: 'password' }];
  component = mount(ConnectionsDialog, {
    target,
    props: {
      initialId: profile.id,
      onconnected: connected,
      ondisconnected: disconnected,
      onclose: close,
    },
  });
  flushSync();
  expect(labelInput('Authentication').value).toBe('password');
});

it('reports changed keys or auth failures in place without remembering edited details', async () => {
  vi.mocked(api.connectSftp).mockRejectedValue(
    new Error('Host key changed; blocked'),
  );
  change('Name', 'Do not save');
  submit();
  await vi.waitFor(() => {
    flushSync();
    expect(target.querySelector('[role="alert"]')?.textContent).toContain(
      'Host key changed',
    );
  });
  expect(preferences.sftpProfiles).toEqual([profile]);
  expect(connected).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
});

it('does not save edits when Remember is unchecked', async () => {
  change('Name', 'Temporary');
  target.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click();
  submit();
  await vi.waitFor(() => expect(connected).toHaveBeenCalledOnce());
  expect(preferences.sftpProfiles).toEqual([profile]);
});

it('disconnects the selected connection', async () => {
  [...target.querySelectorAll<HTMLButtonElement>('button')]
    .find((button) => button.textContent === 'Disconnect')!
    .click();
  await vi.waitFor(() => expect(disconnected).toHaveBeenCalledWith(profile.id));
  expect(api.disconnectSftp).toHaveBeenCalledWith(profile.id);
});

it('forgets a saved connection without disconnecting it', () => {
  [...target.querySelectorAll<HTMLButtonElement>('button')]
    .find((button) => button.textContent === 'Forget')!
    .click();
  flushSync();
  expect(preferences.sftpProfiles).toEqual([]);
  expect(api.saveConfig).not.toHaveBeenCalled(); // saved after the debounce
  expect(api.disconnectSftp).not.toHaveBeenCalled();
  expect(labelInput('Saved connection').value).toBe('');
});
