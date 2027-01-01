// Writes a gzip copy beside each file of assets/ once the interface is built: build.rs embeds both, and the server sends
// the copy to a browser that accepts it, about a quarter of the size. Made once here, with the zlib of Node.js, rather
// than by the server on each request. The same file always gives the same bytes: no time or name goes in the header.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { gzipSync } from 'node:zlib';

export function compressAssets(outDir) {
  const assets = path.join(outDir, 'assets');
  for (const name of readdirSync(assets).filter((file) => !file.endsWith('.gz'))) {
    const file = path.join(assets, name);
    const content = readFileSync(file);
    const compressed = gzipSync(content, { level: 9 });
    // An image or a font is compressed already.
    if (compressed.length < content.length) writeFileSync(`${file}.gz`, compressed);
  }
}

export function compressAssetsPlugin() {
  let outDir;
  return {
    name: 'compress-assets',
    apply: 'build',
    configResolved(config) {
      outDir = path.resolve(config.root, config.build.outDir);
    },
    // Not closeBundle, which Vite also runs after a build that failed: what it threw hid the error of the build.
    writeBundle() {
      compressAssets(outDir);
    },
  };
}
