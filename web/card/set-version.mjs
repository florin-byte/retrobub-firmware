import { readdir, readFile, writeFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

export async function setVersion(version, root = new URL('./', import.meta.url)) {
  if (!/^\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?$/.test(version ?? '')) {
    throw new Error('Usage: node web/card/set-version.mjs <version>, for example 1.0.1');
  }
  const packageURL = new URL('package.json', root);
  const indexURL = new URL('index.html', root);
  const metadata = JSON.parse(await readFile(packageURL, 'utf8'));
  let html = await readFile(indexURL, 'utf8');
  const files = [];
  async function modules(directory) {
    for (const entry of await readdir(new URL(directory, root), { withFileTypes: true })) {
      const path = `${directory}${entry.name}`;
      if (entry.isDirectory()) await modules(`${path}/`);
      else if (entry.isFile() && path.endsWith('.js')) files.push(`./${path}`);
    }
  }
  for (const entry of await readdir(root, { withFileTypes: true })) {
    if (entry.isFile() && entry.name.endsWith('.js')) files.push(`./${entry.name}`);
  }
  await modules('lib/');
  const imports = Object.fromEntries(files.sort().map(path => [path, `${path}?v=${version}`]));
  const map = `\n${JSON.stringify({ imports }, null, 2)}\n  `;
  const hash = createHash('sha256').update(map).digest('base64');
  if (!/<script type="importmap">[\s\S]*?<\/script>/.test(html)) {
    throw new Error('index.html has no import map');
  }
  html = html.replace(/<script type="importmap">[\s\S]*?<\/script>/,
    `<script type="importmap">${map}</script>`);
  html = html.replace(/script-src 'self'(?: 'sha256-[^']*')?;/,
    `script-src 'self' 'sha256-${hash}';`);
  html = html.replace(/(<script type="module" src=")app\.js(?:\?v=[^"]*)?("[^>]*>)/,
    `$1app.js?v=${version}$2`);
  metadata.version = version;
  await writeFile(packageURL, `${JSON.stringify(metadata, null, 2)}\n`);
  await writeFile(indexURL, html);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await setVersion(process.argv[2]);
  console.log(`Card page version set to ${process.argv[2]}`);
}
