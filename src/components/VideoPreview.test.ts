// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import VideoPreview from './VideoPreview.svelte';
import { api } from '../filesystem/api';

vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (token: string, protocol: string) =>
    `${protocol}://localhost/${token}`,
}));
vi.mock('../filesystem/api', () => ({
  api: { openMedia: vi.fn() },
  errorMessage: (cause: unknown) => String(cause),
}));

let component: ReturnType<typeof mount> | undefined;
let target: HTMLDivElement;
const onerror = vi.fn();

beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal('MediaError', {
    MEDIA_ERR_DECODE: 3,
    MEDIA_ERR_SRC_NOT_SUPPORTED: 4,
  });
  vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
  target = document.createElement('div');
  document.body.append(target);
});
afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  target.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function show(path: string) {
  component = mount(VideoPreview, {
    target,
    props: { path, name: 'clip.mp4', onerror },
  });
  await vi.waitFor(() => expect(api.openMedia).toHaveBeenCalled());
  await tick();
  flushSync();
  return target.querySelector('video');
}

it('streams an opened local file through the media protocol', async () => {
  vi.mocked(api.openMedia).mockResolvedValue('token1');
  const video = await show('/videos/clip.mp4');
  expect(api.openMedia).toHaveBeenCalledWith('/videos/clip.mp4');
  expect(video?.getAttribute('src')).toBe('media://localhost/token1');
  expect(onerror).not.toHaveBeenCalled();
});

it('explains formats the platform cannot play', async () => {
  vi.mocked(api.openMedia).mockResolvedValue('token1');
  const video = (await show('/videos/clip.mkv'))!;
  Object.defineProperty(video, 'error', { value: { code: 4, message: '' } });
  video.dispatchEvent(new Event('error'));
  expect(onerror).toHaveBeenCalledWith(
    'This video format or codec cannot be played here.',
  );
});

it('refuses remote videos without opening them', async () => {
  component = mount(VideoPreview, {
    target,
    props: { path: 'sftp://work/home/clip.mp4', name: 'clip.mp4', onerror },
  });
  await tick();
  expect(onerror).toHaveBeenCalledWith(
    'Videos can only be played from local folders.',
  );
  expect(api.openMedia).not.toHaveBeenCalled();
});
