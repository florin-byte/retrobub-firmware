import { readFile } from 'node:fs/promises';
import { readGenres } from '../lib/genres.js';
import { NodeFS } from './node-fs.js';
import { pillowDecoder } from './decode.js';
import { prepareCard, writePrepared } from '../lib/prepare.js';

if (process.argv[2]) {
  const decoder = pillowDecoder();
  try {
    const prepared = await prepareCard(new NodeFS(process.argv[2]), {
      genres: readGenres(new Uint8Array(await readFile(new URL('../lib/genres.rbn', import.meta.url)))),
      decode: decoder.decode,
      download: false,
      external: process.argv[3] ? new NodeFS(process.argv[3]) : null,
    });
    await writePrepared(new NodeFS(process.argv[2]), prepared);
    console.log(JSON.stringify(prepared.summary));
  } finally {
    decoder.close();
  }
}
