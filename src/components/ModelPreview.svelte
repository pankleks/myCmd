<script lang="ts">
  import { onMount, tick, type Snippet } from 'svelte';
  import { api, errorMessage } from '../filesystem/api';
  import {
    createModelScene,
    createRenderer,
    loadThree,
    parseModel,
  } from '../utils/modelScene';
  import type { ModelFormat } from '../utils/viewer';

  let {
    path,
    name,
    format,
    autofocus = false,
    onerror,
    oncontrols,
  }: {
    path: string;
    name: string;
    format: ModelFormat;
    autofocus?: boolean;
    onerror: (message: string) => void;
    oncontrols?: (controls: Snippet | undefined) => void;
  } = $props();

  let host: HTMLDivElement;
  let loading = $state(true);
  let triangles = $state(0);
  let size = $state<[number, number, number]>();
  let triangleLabel = $derived(
    `${triangles.toLocaleString()} ${triangles === 1 ? 'triangle' : 'triangles'}`,
  );
  let wireframe = $state(false);
  /** Picture saved in a 3MF file, shown when the model itself cannot be. */
  let picture = $state('');
  let notice = $state('');
  let disposed = false;
  let resetView: (() => void) | undefined;
  let setWireframe: ((on: boolean) => void) | undefined;
  let cleanup: (() => void) | undefined;

  const formatSize = (value: number) =>
    value.toLocaleString(undefined, { maximumFractionDigits: 2 });

  async function initialize() {
    try {
      const [data, THREE, { OrbitControls }] = await Promise.all([
        format === 'stl' ? api.readStlPreview(path) : api.read3mfPreview(path),
        loadThree(),
        import('three/examples/jsm/controls/OrbitControls.js'),
      ]);
      if (disposed) return;
      const parsed = await parseModel(THREE, format, data);
      const model = createModelScene(THREE, parsed);
      if (disposed) return model.dispose();
      size = model.size;
      triangles = model.triangles;
      const { scene, camera } = model;
      let renderer;
      try {
        renderer = createRenderer(THREE);
      } catch (cause) {
        model.dispose();
        throw cause;
      }
      renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
      renderer.setClearColor(0x171b23);
      renderer.domElement.setAttribute('aria-label', `3D view of ${name}`);
      host.append(renderer.domElement);

      // No keyboard panning: arrow keys move through the folder's files.
      const controls = new OrbitControls(camera, renderer.domElement);
      const render = () => renderer.render(scene, camera);
      controls.addEventListener('change', render);

      resetView = () => {
        model.frame();
        controls.target.set(0, 0, 0);
        controls.update();
        render();
      };
      setWireframe = (on) => {
        model.setWireframe(on);
        render();
      };
      const resize = () => {
        const { clientWidth: width, clientHeight: height } = host;
        if (!width || !height) return;
        renderer.setSize(width, height, false);
        camera.aspect = width / height;
        camera.updateProjectionMatrix();
        render();
      };
      const observer = new ResizeObserver(resize);
      observer.observe(host);
      resize();
      resetView();

      cleanup = () => {
        observer.disconnect();
        controls.dispose();
        model.dispose();
        renderer.dispose();
        // WebViews allow only a few live WebGL contexts; free this one now.
        renderer.forceContextLoss();
        renderer.domElement.remove();
      };
      loading = false;
      await tick();
      if (!disposed && autofocus) host.focus({ preventScroll: true });
    } catch (cause) {
      if (disposed) return;
      const message = errorMessage(cause);
      if (format === '3mf' && (await showSavedPicture(message))) return;
      if (!disposed) onerror(`Cannot preview model: ${message}`);
    }
  }

  /** Too large or no WebGL: a slicer's picture is better than an error. */
  async function showSavedPicture(reason: string) {
    try {
      const url = await api.read3mfPicture(path);
      if (disposed) return true;
      picture = url;
      notice = `${reason.replace(/\.?$/, '.')} Showing the picture saved in the file.`;
      loading = false;
      return true;
    } catch {
      return false;
    }
  }

  onMount(() => {
    oncontrols?.(modelToolbar);
    void initialize();
    return () => {
      disposed = true;
      oncontrols?.(undefined);
      cleanup?.();
    };
  });
</script>

{#snippet modelToolbar()}
  <div class="model-toolbar" role="toolbar" aria-label="3D model controls">
    {#if size}<span
        title={format === '3mf'
          ? 'Model units, usually millimetres'
          : 'STL files have no unit; usually millimetres'}
        >{size.map(formatSize).join(' × ')}</span
      >
      <span>{triangleLabel}</span>{/if}
    <button
      disabled={loading || !!picture}
      aria-pressed={wireframe}
      onclick={() => {
        wireframe = !wireframe;
        setWireframe?.(wireframe);
      }}>Wireframe</button
    >
    <button disabled={loading || !!picture} onclick={() => resetView?.()}
      >Reset view</button
    >
  </div>
{/snippet}

<div class="model-preview">
  {#if !oncontrols}{@render modelToolbar()}{/if}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (focus keeps viewer keys working) -->
  <div
    class="model-canvas"
    bind:this={host}
    role="region"
    aria-label={`3D preview of ${name}. Drag to rotate, right-drag to pan, scroll to zoom.`}
    tabindex="0"
    hidden={!!picture}
  ></div>
  {#if picture}
    <p class="model-notice" role="status">{notice}</p>
    <div class="image-preview model-picture">
      <img
        src={picture}
        alt={`Picture saved in ${name}`}
        draggable="false"
        onerror={() =>
          onerror('The picture saved in this file could not be displayed.')}
      />
    </div>
  {/if}
  {#if loading}<div class="viewer-loading" role="status">
      Loading model…
    </div>{/if}
</div>

<style>
  .model-preview {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
  }
  .model-toolbar {
    display: flex;
    flex-wrap: nowrap;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    white-space: nowrap;
  }
  .model-toolbar span {
    color: var(--text-secondary);
  }
  .model-toolbar button {
    font-size: 13px;
    min-width: 0;
    padding: 3px 8px;
  }
  .model-canvas {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .model-canvas[hidden] {
    display: none;
  }
  .model-notice {
    margin: 0;
    padding: 6px 12px;
    color: var(--text-secondary);
    font-size: 13px;
  }
  .model-picture {
    position: relative;
    flex: 1;
    min-height: 0;
  }
  .model-canvas:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  .model-canvas :global(canvas) {
    display: block;
    width: 100%;
    height: 100%;
    touch-action: none;
  }
</style>
