import { strToU8, zipSync } from 'three/examples/jsm/libs/fflate.module.js';

/** Binary STL whose first triangle (if any) spans 10 × 20 × 30. */
export function binaryStl(triangles = 1): ArrayBuffer {
  const buffer = new ArrayBuffer(84 + 50 * triangles);
  const view = new DataView(buffer);
  view.setUint32(80, triangles, true);
  if (triangles)
    [0, 0, 0, 10, 0, 0, 0, 20, 30].forEach((value, index) =>
      view.setFloat32(84 + 12 + index * 4, value, true),
    );
  return buffer;
}

/**
 * 3MF package with one 10 × 20 × 30 triangle, placed twice by the build so
 * both copies share one geometry; `color` gives it a base material.
 */
export function threeMf({ color }: { color?: string } = {}): ArrayBuffer {
  const material = color
    ? `<basematerials id="1"><base name="red" displaycolor="${color}"/></basematerials>`
    : '';
  const properties = color ? ' pid="1" pindex="0"' : '';
  const model = `<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
 <resources>${material}
  <object id="2" type="model"${properties}><mesh>
   <vertices><vertex x="0" y="0" z="0"/><vertex x="10" y="0" z="0"/><vertex x="0" y="20" z="30"/></vertices>
   <triangles><triangle v1="0" v2="1" v3="2"/></triangles>
  </mesh></object>
 </resources>
 <build><item objectid="2"/><item objectid="2" transform="1 0 0 0 1 0 0 0 1 0 0 0"/></build>
</model>`;
  const rels = `<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>`;
  const zip = zipSync({
    '_rels/.rels': strToU8(rels),
    '3D/3dmodel.model': strToU8(model),
  });
  return zip.buffer.slice(zip.byteOffset, zip.byteOffset + zip.byteLength);
}
