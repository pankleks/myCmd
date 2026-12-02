// three.js is loaded on demand; this module only imports its types.
import type * as Three from 'three';
import type { ModelFormat } from './viewer';

export type ThreeModule = typeof Three;

/** Colour of models that do not bring their own. */
const MODEL_COLOR = 0x8fb4e6;

export function loadThree() {
  return import('three');
}

export function createRenderer(
  THREE: ThreeModule,
  options: Three.WebGLRendererParameters = {},
) {
  try {
    return new THREE.WebGLRenderer({ antialias: true, ...options });
  } catch {
    throw new Error(
      'WebGL is not available, so 3D models cannot be shown here.',
    );
  }
}

/** Builds the model from file bytes; each loader is fetched when first used. */
export async function parseModel(
  THREE: ThreeModule,
  format: ModelFormat,
  data: ArrayBuffer,
): Promise<Three.Object3D> {
  if (format === 'stl') {
    const { STLLoader } =
      await import('three/examples/jsm/loaders/STLLoader.js');
    const geometry = new STLLoader().parse(data);
    const colored = (geometry as { hasColors?: boolean }).hasColors === true;
    return new THREE.Mesh(
      geometry,
      new THREE.MeshStandardMaterial({
        color: colored ? 0xffffff : MODEL_COLOR,
        vertexColors: colored,
        metalness: 0.1,
        roughness: 0.6,
        side: THREE.DoubleSide,
      }),
    );
  }
  const { ThreeMFLoader } =
    await import('three/examples/jsm/loaders/3MFLoader.js');
  const model = new ThreeMFLoader().parse(data);
  // Parts without a colour or material get the loader's plain white.
  for (const material of materials(model))
    if (
      material.name === THREE.Loader.DEFAULT_MATERIAL_NAME &&
      'color' in material
    )
      (material.color as Three.Color).set(MODEL_COLOR);
  return model;
}

function meshes(root: Three.Object3D) {
  const found: Three.Mesh[] = [];
  root.traverse((node) => {
    if ((node as Three.Mesh).isMesh) found.push(node as Three.Mesh);
  });
  return found;
}

/** Each material once; 3MF build items share them between copies. */
function materials(root: Three.Object3D) {
  return new Set(meshes(root).flatMap((mesh) => [mesh.material].flat()));
}

/**
 * A lit scene with the model centred at the origin, shown Z-up, and a camera
 * placed by `frame()` so the whole model is visible from the front corner.
 */
export function createModelScene(THREE: ThreeModule, model: Three.Object3D) {
  const parts = meshes(model);
  const used = materials(model);
  const dispose = () => {
    for (const geometry of new Set(parts.map((mesh) => mesh.geometry)))
      geometry.dispose();
    for (const material of used) {
      (material as Three.MeshStandardMaterial).map?.dispose();
      material.dispose();
    }
  };
  const triangles = parts.reduce((sum, { geometry }) => {
    const count =
      geometry.index?.count ?? geometry.attributes.position?.count ?? 0;
    return sum + count / 3;
  }, 0);
  if (!triangles) {
    dispose();
    throw new Error('The model has no triangles.');
  }

  // STL and 3MF models are Z-up; three.js is Y-up.
  model.rotation.x = -Math.PI / 2;
  const pivot = new THREE.Group();
  pivot.add(model);
  pivot.updateMatrixWorld(true);
  const box = new THREE.Box3().setFromObject(pivot);
  const extent = box.getSize(new THREE.Vector3());
  // Width, depth and height in the model's own axes.
  const size: [number, number, number] = [extent.x, extent.z, extent.y];
  pivot.position.sub(box.getCenter(new THREE.Vector3()));
  const radius = box.getBoundingSphere(new THREE.Sphere()).radius || 1;

  const scene = new THREE.Scene();
  scene.add(pivot);
  scene.add(new THREE.HemisphereLight(0xffffff, 0x404050, 1.2));
  const camera = new THREE.PerspectiveCamera(45, 1, radius / 100, radius * 100);
  // A light attached to the camera keeps the visible side lit.
  const light = new THREE.DirectionalLight(0xffffff, 1.8);
  light.position.set(1, 1, 2);
  camera.add(light);
  scene.add(camera);

  return {
    scene,
    camera,
    size,
    triangles,
    setWireframe(on: boolean) {
      for (const material of used)
        if ('wireframe' in material) material.wireframe = on;
    },
    frame() {
      // Fit the bounding sphere in the narrower field of view.
      const vertical = (camera.fov * Math.PI) / 360;
      const horizontal = Math.atan(Math.tan(vertical) * camera.aspect);
      const distance = radius / Math.sin(Math.min(vertical, horizontal));
      camera.position.set(1, 0.8, 1).normalize().multiplyScalar(distance);
      camera.lookAt(0, 0, 0);
    },
    dispose,
  };
}
