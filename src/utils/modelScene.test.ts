// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import * as THREE from 'three';
import { createModelScene, parseModel } from './modelScene';
import { binaryStl, threeMf } from '../test/models';

function materialsOf(scene: THREE.Object3D) {
  const found = new Set<THREE.MeshStandardMaterial>();
  scene.traverse((node) => {
    if (node instanceof THREE.Mesh) found.add(node.material);
  });
  return [...found];
}

it('centres an STL model and reports its size in the model axes', async () => {
  const model = createModelScene(
    THREE,
    await parseModel(THREE, 'stl', binaryStl()),
  );
  expect(model.size.map((value) => Math.round(value))).toEqual([10, 20, 30]);
  expect(model.triangles).toBe(1);
  const box = new THREE.Box3().setFromObject(model.scene.children[0]);
  expect(box.getCenter(new THREE.Vector3()).length()).toBeCloseTo(0);
  // Z-up model: its 30 high side is three.js Y.
  expect(box.getSize(new THREE.Vector3()).y).toBeCloseTo(30);
});

it('counts every 3MF build item and colours parts without a material', async () => {
  const model = createModelScene(
    THREE,
    await parseModel(THREE, '3mf', threeMf()),
  );
  expect(model.triangles).toBe(2);
  expect(model.size.map((value) => Math.round(value))).toEqual([10, 20, 30]);
  const [material] = materialsOf(model.scene);
  expect(material.color.getHex()).toBe(0x8fb4e6);
});

it('keeps 3MF base material colours', async () => {
  const model = createModelScene(
    THREE,
    await parseModel(THREE, '3mf', threeMf({ color: '#FF0000' })),
  );
  const colors = materialsOf(model.scene).map((material) =>
    material.vertexColors ? 'vertex' : material.color.getHexString(),
  );
  expect(colors).toEqual(['ff0000']);
});

it('switches wireframe on all materials and frees shared resources once', async () => {
  const model = createModelScene(
    THREE,
    await parseModel(THREE, '3mf', threeMf()),
  );
  const materials = materialsOf(model.scene);
  model.setWireframe(true);
  expect(materials.every((material) => material.wireframe)).toBe(true);
  const disposed = vi.fn();
  materials[0].addEventListener('dispose', disposed);
  model.dispose();
  expect(disposed).toHaveBeenCalledOnce();
});

it('rejects models without triangles', async () => {
  expect(() => createModelScene(THREE, new THREE.Group())).toThrow(
    'no triangles',
  );
  const empty = await parseModel(THREE, 'stl', binaryStl(0));
  expect(() => createModelScene(THREE, empty)).toThrow('no triangles');
});
