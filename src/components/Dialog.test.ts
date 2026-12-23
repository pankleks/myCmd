// @vitest-environment jsdom
import { createRawSnippet, flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import Dialog from './Dialog.svelte';

const html = (source: string) =>
  createRawSnippet(() => ({ render: () => `<div>${source}</div>` }));
let target: HTMLDivElement;
let component: ReturnType<typeof mount> | undefined;

function show(body: string, buttons: string, props = {}) {
  component = mount(Dialog, {
    target,
    props: {
      title: 'Title',
      onclose: vi.fn(),
      children: html(body),
      actions: html(buttons),
      ...props,
    },
  });
  flushSync();
}
beforeEach(() => {
  // jsdom has no modal dialogs.
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
    this.dispatchEvent(new Event('close'));
  };
  target = document.body.appendChild(document.createElement('div'));
});
afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  target.remove();
});

const buttons =
  '<button id="cancel">Cancel</button><button id="ok">OK</button>';

it.each([
  ['the first button', '<p>Sure?</p>', buttons, 'cancel'],
  ['the first field', '<input id="a"><input id="b">', buttons, 'a'],
  ['a field that is enabled', '<input disabled><input id="b">', buttons, 'b'],
  [
    'the marked element',
    '<input id="a">',
    '<button>Cancel</button><button id="ok" data-autofocus>OK</button>',
    'ok',
  ],
])('starts on %s', (_name, body, actions, id) => {
  show(body, actions);
  expect(document.activeElement?.id).toBe(id);
});

it('names the dialog by its title and shows messages next to the buttons', () => {
  show('', buttons, { error: 'It failed', status: 'Working' });
  const dialog = target.querySelector('dialog')!;
  const title = document.getElementById(
    dialog.getAttribute('aria-labelledby')!,
  );
  expect(title?.textContent).toBe('Title');
  const footer = target.querySelector('footer')!;
  expect(footer.querySelector('[role="alert"]')?.textContent).toBe('It failed');
  expect(footer.querySelector('[role="status"]')?.textContent).toBe('Working');
});

it('leaves closing to the caller, also when the browser closes it', async () => {
  const onclose = vi.fn();
  show('', buttons, { onclose });
  const dialog = target.querySelector('dialog')!;
  const cancel = new Event('cancel', { cancelable: true });
  dialog.dispatchEvent(cancel);
  expect(cancel.defaultPrevented).toBe(true);
  expect(onclose).toHaveBeenCalledOnce();

  dialog.close();
  await vi.waitFor(() => expect(onclose).toHaveBeenCalledTimes(2));
  await tick();
  expect(dialog.open).toBe(true);
});
