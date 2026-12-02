import type { WebGLRenderer } from 'three';
import { api } from '../filesystem/api';
import {
  createModelScene,
  createRenderer,
  loadThree,
  parseModel,
} from './modelScene';
import type { ModelFormat } from './viewer';

type Kit = {
  THREE: Awaited<ReturnType<typeof loadThree>>;
  renderer: WebGLRenderer;
};

// One hidden renderer for every tile: a WebView allows only a few live WebGL
// contexts. A failure is kept, so a missing WebGL is reported once per tile
// without new attempts.
let shared: Promise<Kit> | undefined;

function kit(side: number) {
  shared ??= loadThree().then((THREE) => {
    const renderer = createRenderer(THREE, { alpha: true });
    renderer.setPixelRatio(1);
    renderer.setSize(side, side, false);
    renderer.setClearColor(0x000000, 0);
    // The WebView may take the context back; build a new one next time.
    renderer.domElement.addEventListener(
      'webglcontextlost',
      () => {
        shared = undefined;
        renderer.dispose();
      },
      { once: true },
    );
    return { THREE, renderer };
  });
  return shared;
}

/**
 * A square thumbnail of a 3D model as a data URL. A 3MF model shows the
 * picture its slicer saved, when there is one; otherwise the model is drawn
 * on a transparent background.
 */
export async function modelThumbnail(
  path: string,
  format: ModelFormat,
  side: number,
  signal: AbortSignal,
): Promise<string> {
  if (format === '3mf') {
    try {
      return await api.read3mfThumbnail(path, side);
    } catch {
      // No usable picture: draw the model. Real file errors come from there.
    }
    signal.throwIfAborted();
  }
  const data = await (format === 'stl'
    ? api.readStlPreview(path)
    : api.read3mfPreview(path));
  signal.throwIfAborted();
  const { THREE, renderer } = await kit(side);
  signal.throwIfAborted();
  const model = createModelScene(THREE, await parseModel(THREE, format, data));
  try {
    model.frame();
    renderer.render(model.scene, model.camera);
    // Read the picture in the same task, before the buffer is cleared.
    return renderer.domElement.toDataURL('image/png');
  } finally {
    model.dispose();
  }
}

/** For tests. */
export function resetModelThumbnails() {
  shared = undefined;
}
