// Copies runtime files of npm packages into public/, which Vite serves as is.
import { cp, mkdir } from 'node:fs/promises';

const pdfjs = new URL('../public/pdfjs/', import.meta.url);
await mkdir(pdfjs, { recursive: true });
for (const name of ['cmaps', 'standard_fonts', 'wasm', 'LICENSE']) {
  await cp(
    new URL(`../node_modules/pdfjs-dist/${name}`, import.meta.url),
    new URL(name, pdfjs),
    { recursive: true },
  );
}

// libopenmpt for tracker modules; public/openmpt/processor.js imports it.
await cp(
  new URL('../node_modules/chiptune3/libopenmpt.worklet.js', import.meta.url),
  new URL('../public/openmpt/libopenmpt.worklet.js', import.meta.url),
);
