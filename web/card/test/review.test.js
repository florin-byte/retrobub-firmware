import test from 'node:test';
import { readFileSync } from 'node:fs';
import { readGenres } from '../lib/genres.js';
import assert from 'node:assert/strict';
import { performance } from 'node:perf_hooks';
import { readdirSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { prepareCard as prepareWithGenres, writePrepared } from '../lib/prepare.js';
import { scanCard as scanWithGenres } from '../lib/scan.js';
import { artChoices, Downloader } from '../lib/art.js';
import { decodeImage } from '../lib/browser-fs.js';
import { reportTitle } from '../lib/notes.js';

const testGenreBytes = new Uint8Array(readFileSync(new URL('../lib/genres.rbn', import.meta.url)));
const testGenres = readGenres(testGenreBytes);

// Tests use the shipped table locally; cover fetch mocks remain specific to covers.
const prepareCard = (card, options = {}) => prepareWithGenres(card, { genres: testGenres, ...options });
const scanCard = (card, options = {}) => scanWithGenres(card, { genres: testGenres, ...options });

const encoder = new TextEncoder();
const token = new Uint8Array([137, 80, 78, 71, 240]);
const image = () => ({ width: 1, height: 1, data: new Uint8Array([240, 0, 0, 255]) });
const decode = async () => image();
const missing = () => Object.assign(new Error('Missing file'), { name: 'NotFoundError' });
class MemoryFS {
  constructor(files = {}) {
    this.files = new Map(Object.entries(files).map(([path, bytes]) =>
      [path, typeof bytes === 'string' ? encoder.encode(bytes) : bytes]));
    this.operations = [];
    this.listCalls = new Map();
  }
  async list(path) {
    this.listCalls.set(path, (this.listCalls.get(path) ?? 0) + 1);
    const prefix = path ? `${path}/` : '';
    const entries = new Map();
    for (const file of this.files.keys()) {
      if (!file.startsWith(prefix)) continue;
      const parts = file.slice(prefix.length).split('/');
      entries.set(parts[0], { name: parts[0], kind: parts.length > 1 ? 'directory' : 'file' });
    }
    if (path && !entries.size) throw missing();
    return [...entries.values()];
  }
  async read(path) {
    if (!this.files.has(path)) throw missing();
    return this.files.get(path);
  }
  async write(path, bytes) {
    this.operations.push(['write', path]);
    this.files.set(path, bytes);
  }
  async remove(path) {
    this.operations.push(['remove', path]);
    this.files.delete(path);
  }
}
async function savedCard() {
  const card = new MemoryFS({ 'A.gb': '', 'A.png': token });
  const prepared = await prepareCard(card, { decode, download: false });
  await writePrepared(card, prepared);
  card.files.delete('A.png');
  card.operations = [];
  return { card, prepared };
}
const offline = async () => { throw new Error('Offline'); };

test('GB-434g: failed lists warn even when exact-name covers download; writing still completes', async () => {
  for (const fetch of [offline, async url => url.includes('api.github.com')
    ? { ok: false, status: 429 } : { ok: true, arrayBuffer: async () => token.buffer }]) {
    const card = new MemoryFS({ 'A.gb': '', 'B.gb': '' });
    const prepared = await prepareCard(card, { decode, fetch });
    assert.equal(prepared.outcome.warning, true);
    assert.match(prepared.outcome.message, /No cover lists could be read/);
    assert.match(prepared.outcome.message, /Run Prepare card again later/);
    assert(!prepared.notes.some(note => note.kind === 'cover-absent'));
    await writePrepared(card, prepared);
    assert.deepEqual(card.files.get('games/index.rbg'), prepared.index);
  }
});

test('GB-434g: network warning threshold is strictly above a quarter of needed covers', async () => {
  for (const failures of [1, 2]) {
    const card = new MemoryFS({ 'A.gb': '', 'B.gb': '', 'C.gb': '', 'D.gb': '',
      'Own.gb': '', 'Own.png': token });
    const names = ['A', 'B', 'C', 'D'];
    const prepared = await prepareCard(card, { decode, fetch: async url => {
      if (url.includes('api.github.com')) {
        return { ok: true, json: async () => ({
          tree: names.map(name => ({ path: `Named_Boxarts/${name}.png` })),
        }) };
      }
      if (names.slice(0, failures).some(name => url.endsWith(`/${name}.png`))) throw new Error('Offline');
      return { ok: true, arrayBuffer: async () => token.buffer };
    } });
    assert.equal(prepared.downloads.needed, 4);
    assert.equal(prepared.downloads.failed, failures);
    assert.equal(prepared.outcome.warning, failures > 1);
    assert.equal(prepared.summary.own, 1);
  }
});

test('GB-434g: missing titles and image 404s are distinct from network and raw-host limits', async () => {
  for (const status of [404, 429, 500]) {
    const prepared = await prepareCard(new MemoryFS({ 'A.gb': '', 'Missing.gb': '' }), {
      decode, fetch: async url => url.includes('api.github.com')
        ? { ok: true, json: async () => ({ tree: [{ path: 'Named_Boxarts/A.png' }] }) }
        : { ok: false, status },
    });
    assert.equal(prepared.downloads.failed, status === 404 ? 0 : 1);
    assert.equal(prepared.outcome.warning, status !== 404);
    assert(prepared.notes.some(note => note.path === 'Missing.gb' && note.kind === 'cover-absent'));
  }
  const disabled = await prepareCard(new MemoryFS({ 'A.gb': '' }), { decode, download: false });
  assert.equal(disabled.outcome.warning, false);
  assert.equal(disabled.downloads.needed, 0);
});

test('GB-434g: a raw-host limit counts all later blocked games and preserves previous covers', async () => {
  const { card } = await savedCard();
  for (const name of ['B', 'C', 'D', 'E', 'F']) card.files.set(`${name}.gb`, token);
  const prepared = await prepareCard(card, { decode, redownload: true, fetch: async url =>
    url.includes('api.github.com') ? { ok: true, json: async () => ({
      tree: ['A', 'B', 'C', 'D', 'E', 'F'].map(name => ({ path: `Named_Boxarts/${name}.png` })),
    }) } : { ok: false, status: 429 },
  });
  assert.equal(prepared.downloads.failed, 6);
  assert.equal(prepared.summary.kept, 1);
  assert.equal(prepared.outcome.warning, true);
});

test('GB-434g: notes group by kind; normal disc data does not inflate notices', async () => {
  const card = new MemoryFS({
    'cores/Saturn/core.json': JSON.stringify({ metadata: { id: 'Retro-Bub.Saturn', name: 'Saturn' } }),
    'cores/Saturn/files.json': JSON.stringify({ files: [{ id: 0, user_selected: true,
      extensions: ['cue', 'bin'] }] }),
    'Disc.cue': 'FILE "Track.bin" BINARY', 'Track.bin': '', 'Missing.gb': '',
    'roms/settings/Hidden.gb': '', 'MUOS/info/catalogue/Unknown/box/A.png': token,
  });
  const prepared = await prepareCard(card, { decode, fetch: async () => ({
    ok: true, json: async () => ({ tree: [] }),
  }) });
  assert(prepared.notes.every(note => typeof note.kind === 'string'));
  assert.equal(prepared.notes.filter(note => note.kind === 'disc-data').length, 1);
  assert.equal(reportTitle(prepared.notes), 'Notices (4); files left aside normally (1)');
  const report = new TextDecoder().decode(prepared.report);
  assert.match(report, /1 disc files are part of a game named by a .cue — normal/);
  assert.match(report, /2 games have no cover with their title/);
  assert(report.indexOf('2 games have no cover') < report.indexOf('Track.bin:'));
  assert(report.indexOf('reserved folders') < report.indexOf('Track.bin:'));
  await writePrepared(card, prepared);
  assert.equal(new TextDecoder().decode(card.files.get('games/index-report.txt')), report);
});

test('review 2: refresh falls back to the old cover offline, at a limit, or on a missing title', async () => {
  for (const fetch of [offline, async () => ({ ok: false, status: 429 }),
    async url => url.includes('api.github.com')
      ? { ok: true, json: async () => ({ tree: [] }) } : { ok: false, status: 404 }]) {
    const { card, prepared } = await savedCard();
    const refreshed = await prepareCard(card, { decode, redownload: true, fetch });
    assert.equal(refreshed.summary.kept, 1);
    assert.deepEqual(refreshed.thumbs, prepared.thumbs);
    assert.deepEqual(card.operations, []);
  }
});

test('review 3: clean swaps, back up before removal, recover, and remove backup after success', async () => {
  const { card, prepared } = await savedCard();
  card.files.set('games/ab.crswap', token);
  card.files.set('games/keep.txt', token);
  card.files.set('games/nested/keep.crswap', token);
  card.files.set('games/index.rbg.old', token);
  const write = card.write.bind(card);
  card.write = async (path, bytes) => {
    if (path === 'games/thumbs.rbt') throw new Error('Card full');
    await write(path, bytes);
  };
  await assert.rejects(writePrepared(card, prepared), /Writing/);
  assert.deepEqual(card.operations.slice(0, 3), [
    ['remove', 'games/ab.crswap'], ['write', 'games/index.rbg.old'], ['remove', 'games/index.rbg'],
  ]);
  assert.deepEqual(await card.read('games/index.rbg.old'), prepared.index);
  assert(card.files.has('games/keep.txt'));
  assert(card.files.has('games/nested/keep.crswap'));
  const recovered = await prepareCard(card, { decode, download: false });
  assert.equal(recovered.summary.kept, 1);
  card.write = write;
  await writePrepared(card, recovered);
  assert(!card.files.has('games/index.rbg.old'));
  assert.deepEqual(await card.read('games/index.rbg'), recovered.index);
});

test('review 3: backup failure keeps the live index and does not replace covers', async () => {
  const { card, prepared } = await savedCard();
  card.write = async () => { throw new Error('Full'); };
  await assert.rejects(writePrepared(card, prepared));
  assert.deepEqual(await card.read('games/index.rbg'), prepared.index);
  assert.deepEqual(await card.read('games/thumbs.rbt'), prepared.thumbs);
});

test('review 6: MUOS catalogue folders are not a source of covers', async () => {
  const card = new MemoryFS({ 'A.gba': '', 'MUOS/info/catalogue/GBA/box/A.png': token });
  const prepared = await prepareCard(card, { decode, download: false });
  assert.equal(prepared.summary.own, 0);
  assert.deepEqual(prepared.warnings.map(note => note.kind), ['console-board']);
});

test('review 7: prepare 5000 games / 10000 local images under ten seconds, no real decoding', async t => {
  const files = {};
  for (let index = 0; index < 5000; index++) {
    files[`Game ${index}.gb`] = '';
    files[`Imgs/Game ${index}.png`] = token;
    files[`Imgs/Unused ${index}.png`] = token;
  }
  const card = new MemoryFS(files);
  const list = card.list.bind(card);
  card.list = async path => {
    // Fail repeated lookups early instead of letting the old quadratic path run for minutes.
    assert((card.listCalls.get(path) ?? 0) < 2, `Repeated directory scan: ${path}`);
    return list(path);
  };
  const started = performance.now();
  const prepared = await prepareCard(card, { decode, download: false });
  const elapsed = performance.now() - started;
  t.diagnostic(`5000 games / 10000 images: ${elapsed.toFixed(1)} ms`);
  assert.equal(prepared.summary.own, 5000);
  // The scan and the art pass may each list a directory once.
  assert((card.listCalls.get('') ?? 0) <= 2);
  assert((card.listCalls.get('Imgs') ?? 0) <= 2);
  assert(elapsed < 10000, `${elapsed.toFixed(1)} ms exceeds 10 seconds`);
});

test('review 7: libretro listing keys are computed once for repeated fuzzy choices', () => {
  const names = Array.from({ length: 10000 }, (_, index) => `Title ${index} (USA)`);
  let normalized = 0;
  const original = String.prototype.normalize;
  String.prototype.normalize = function (...arguments_) {
    normalized++;
    return original.apply(this, arguments_);
  };
  try {
    for (let index = 0; index < 20; index++) {
      assert.deepEqual(artChoices(`Title ${index} (Japan)`, names), [`Title ${index} (USA)`]);
    }
  } finally {
    String.prototype.normalize = original;
  }
  assert(normalized < 11000, `${normalized} normalizations for one listing`);
});

test('review 9: a dangling local libretro link reports a problem and tries external covers', async () => {
  const card = new MemoryFS({ 'A.gb': '', 'A.png': 'Missing.png' });
  const external = new MemoryFS({ 'A.png': token });
  const prepared = await prepareCard(card, {
    external, download: false,
    decode: async bytes => {
      if (bytes[0] !== 137) throw new Error('Invalid PNG');
      return image();
    },
  });
  assert.equal(prepared.summary.own, 1);
  assert(prepared.skipped.some(({ path, message }) => path === 'A.gb' && /Missing.png/.test(message)));
});

test('review 9: folders with missing or broken core.json are skipped with notices', async () => {
  const card = new MemoryFS({ 'A.gb': '', 'cores/Empty/other': '', 'cores/Broken/core.json': '{' });
  const scan = await scanCard(card);
  assert.equal(scan.games.length, 1);
  const prepared = await prepareCard(card, { scan, decode, download: false });
  assert.equal(prepared.warnings.filter(note => note.path?.includes('core.json')).length, 2);
});

test('review 10: API limits still allow exact raw downloads', async () => {
  for (const status of [403, 429]) {
    const urls = [];
    const card = new MemoryFS({ 'A.gb': '', 'B.gb': '' });
    const prepared = await prepareCard(card, {
      decode,
      fetch: async url => {
        urls.push(url);
        return url.includes('api.github.com') ? { ok: false, status }
          : { ok: true, arrayBuffer: async () => token.buffer };
      },
    });
    assert.equal(prepared.summary.downloaded, 2);
    assert.equal(urls.filter(url => url.includes('api.github.com')).length, 1);
    assert.equal(urls.filter(url => url.includes('raw.githubusercontent.com')).length, 2);
  }
});

test('review 10: empty and truncated lists are not cached; storage failures are reported once', async () => {
  for (const data of [{ tree: [] }, { truncated: true, tree: [{ path: 'Named_Boxarts/A.png' }] }]) {
    const saved = [];
    const downloader = new Downloader({
      cache: { set: (...args) => saved.push(args) },
      fetch: async () => ({ ok: true, json: async () => data }),
    });
    await downloader.listing('GB');
    assert.equal(saved.length, 0);
  }
  for (const failing of ['get', 'set']) {
    const warnings = [];
    const downloader = new Downloader({
      warn: warning => warnings.push(warning),
      cache: {
        get: () => { if (failing === 'get') throw new Error('Storage disabled'); },
        set: () => { if (failing === 'set') throw new Error('Storage full'); },
      },
      fetch: async () => ({ ok: true, json: async () => ({ tree: [{ path: 'Named_Boxarts/A.png' }] }) }),
    });
    await downloader.listing('GB');
    await downloader.listing('GBA');
    assert.equal(warnings.filter(warning => /storage/i.test(warning)).length, 1);
  }
});

test('review 11: validate board and empty console pictures before decoding any cover', async () => {
  for (const board of [undefined, [96, 64]]) {
    const calls = [];
    const card = new MemoryFS({ 'A.gb': '', 'A.png': token });
    const icon = new Uint8Array([1]);
    await assert.rejects(prepareCard(card, {
      board, icons: new Map([['Game-Bub.GB', icon]]), download: false,
      decode: async bytes => {
        calls.push(bytes);
        return { width: 1, height: 1, data: new Uint8Array(4) };
      },
    }), board ? /empty/ : /Choose a board/);
    assert(!calls.includes(token));
    assert.deepEqual(card.operations, []);
  }
});

test('review 11: unsafe core IDs cannot receive icons and other games still prepare', async () => {
  for (const id of ['', 'Bad:Core', 'Bad*Core', 'Bad?Core', 'Bad"Core', 'Bad<Core', 'Bad>Core',
    'Bad|Core', 'Bad\u0001Core', 'Bad.', '.', '..']) {
    const cores = [{ id, name: 'Unsafe', tag: 'GB', extensions: ['gb'] }];
    const scan = { cores, games: [{ relative: 'A.gb', core: 0, title: 'A', key: 'a' }], skipped: [] };
    const prepared = await prepareCard(new MemoryFS(), {
      scan, board: [96, 64], icons: new Map([[id, null]]), decode, download: false,
    });
    assert.equal(prepared.games.length, 1);
    assert.equal(prepared.consoles.size, 0);
    assert(prepared.warnings.some(note => /console picture/i.test(note.message)));
  }
});

test('review 12: release the canvas and bitmap on successful decoding and canvas failure', async () => {
  const originalDocument = globalThis.document;
  const originalBitmap = globalThis.createImageBitmap;
  try {
    for (const fail of [false, true]) {
      let closed = false;
      const canvas = { width: 0, height: 0, getContext: () => ({
        drawImage: () => {},
        getImageData: () => { if (fail) throw new Error('Canvas failed'); return image(); },
      }) };
      globalThis.document = { createElement: () => canvas };
      globalThis.createImageBitmap = async () => ({ width: 1, height: 1, close: () => { closed = true; } });
      if (fail) await assert.rejects(decodeImage(token), /Canvas failed/);
      else await decodeImage(token);
      assert.equal(canvas.width, 0);
      assert.equal(canvas.height, 0);
      assert(closed);
    }
  } finally {
    globalThis.document = originalDocument;
    globalThis.createImageBitmap = originalBitmap;
  }
});

test('review 15: report nested reserved folders with games, keeping the script rule', async () => {
  const card = new MemoryFS({
    'A.gb': '', 'cores/Hidden.gb': '', 'roms/games/deep/Hidden.gb': '',
    'roms/settings/Hidden.gba': '', 'roms/system-extra/NoGame.txt': '',
  });
  const scan = await scanCard(card);
  assert.deepEqual(scan.games.map(game => game.relative), ['A.gb']);
  assert(scan.skipped.some(({ path, message }) => path === 'roms/games' && /skipped folder/.test(message)));
  assert(scan.skipped.some(({ path, message }) => path === 'roms/settings' && /skipped folder/.test(message)));
  assert(!scan.skipped.some(({ path }) => path === 'roms/system-extra' || path === 'cores'));
});

test('syntax: node --check every JavaScript file under web/card except test/tmp', () => {
  const root = fileURLToPath(new URL('../', import.meta.url));
  function check(directory) {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = `${directory}/${entry.name}`;
      if (entry.isDirectory()) {
        if (path !== `${root}test/tmp`) check(path);
      } else if (entry.name.endsWith('.js')) {
        const result = spawnSync(process.execPath, ['--check', path], { encoding: 'utf8' });
        assert.equal(result.status, 0, `${path}\n${result.stderr}`);
      }
    }
  }
  check(root.replace(/\/$/, ''));
});

function mockPage(card, { pickerError, permission = 'granted' } = {}) {
  const elements = new Map();
  const element = () => ({
    value: '', checked: false, disabled: false, hidden: false, textContent: '', children: [],
    append(...children) { this.children.push(...children); },
    replaceChildren() { this.children = []; },
    querySelectorAll() { return this.children.flatMap(row => row.children ?? [])
      .filter(child => ['file', 'checkbox'].includes(child.type) || typeof child.onclick === 'function'); },
    setAttribute() {},
    removeAttribute() {},
    addEventListener(name, callback) { this[`on${name}`] = callback; },
  });
  const document = {
    getElementById(id) {
      if (!elements.has(id)) elements.set(id, element());
      return elements.get(id);
    },
    createElement: tag => tag === 'canvas' ? {
      width: 0, height: 0,
      getContext: () => ({ drawImage() {}, getImageData: image }),
    } : element(),
  };
  let permissions = 0;
  function handle(path = '') {
    return {
      kind: 'directory', name: 'Card',
      async requestPermission(options) {
        assert.deepEqual(options, { mode: 'readwrite' });
        permissions++;
        return permission;
      },
      async getDirectoryHandle(name) { return handle(path ? `${path}/${name}` : name); },
      async *entries() {
        for (const entry of await card.list(path)) yield [entry.name, { kind: entry.kind }];
      },
      async getFileHandle(name) {
        const file = path ? `${path}/${name}` : name;
        return {
          getFile: async () => ({ arrayBuffer: async () => (await card.read(file)).buffer }),
          createWritable: async () => ({
            write: async bytes => card.write(file, bytes), close: async () => {}, abort: async () => {},
          }),
        };
      },
      async removeEntry(name) { await card.remove(path ? `${path}/${name}` : name); },
    };
  }
  const root = handle();
  const window = {
    isSecureContext: true, addEventListener() {},
    async showDirectoryPicker() { if (pickerError) throw pickerError; return root; },
  };
  return { document, window, elements, root, permissions: () => permissions };
}
async function withPage(page, action, { genreFetch } = {}) {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = (url, ...args) => String(url).includes('/genres.rbn')
    ? (genreFetch ? genreFetch(url) : Promise.resolve({ ok: true, arrayBuffer: async () => testGenreBytes.buffer }))
    : originalFetch(url, ...args);
  const originalDocument = globalThis.document;
  const originalWindow = globalThis.window;
  globalThis.document = page.document;
  globalThis.window = page.window;
  try {
    await import(`../app.js?review=${Math.random()}`);
    await action(id => page.document.getElementById(id));
  } finally {
    globalThis.fetch = originalFetch;
    globalThis.document = originalDocument;
    globalThis.window = originalWindow;
  }
}

test('GB-434g: browser result displays a warning and grouped notes after an offline preparation', async () => {
  const card = new MemoryFS({ 'A.gb': '' });
  const page = mockPage(card);
  const originalFetch = globalThis.fetch;
  const originalStorage = globalThis.localStorage;
  globalThis.localStorage = { getItem: () => null };
  globalThis.fetch = offline;
  try {
    await withPage(page, async $ => {
      $('download').checked = true;
      await $('choose-card').onclick();
      await $('prepare').onclick();
      assert.equal($('result').hidden, false);
      assert.equal($('result').className, 'warning');
      assert.match($('result-title').textContent, /covers could not be downloaded/);
      assert.match($('status').textContent, /Run Prepare card again later/);
      assert.match($('report').textContent, /cover lists could not be read/);
      assert.equal($('report-title').textContent, 'Notices (3); files left aside normally (0)');
      assert(card.files.has('games/index.rbg'));
    });
  } finally {
    globalThis.fetch = originalFetch;
    globalThis.localStorage = originalStorage;
  }
});

test('app import binds buttons; a failed write retries the prepared result without scanning', async () => {
  const card = new MemoryFS({ 'A.gb': '', 'A.png': token });
  const page = mockPage(card);
  const originalBitmap = globalThis.createImageBitmap;
  let decoded = 0;
  globalThis.createImageBitmap = async () => {
    decoded++;
    return { width: 1, height: 1, close() {} };
  };
  const write = card.write.bind(card);
  card.write = async (path, bytes) => {
    if (path === 'games/thumbs.rbt') throw new Error('Full');
    return write(path, bytes);
  };
  try {
    await withPage(page, async $ => {
      assert.equal(typeof $('choose-card').onclick, 'function');
      assert.equal(typeof $('choose-covers').onclick, 'function');
      await $('choose-card').onclick();
      await $('prepare').onclick();
      assert.equal($('prepare').textContent, 'Write again');
      const listings = new Map(card.listCalls);
      const decodes = decoded;
      assert.equal(decodes, 1);
      card.files.set('B.gb', new Uint8Array());
      card.files.delete('A.png');
      card.write = write;
      await $('prepare').onclick();
      for (const [path, count] of listings) {
        // games/consoles is read once more after the write, to show what the card now holds.
        if (!['games', 'games/consoles'].includes(path)) assert.equal(card.listCalls.get(path), count, `No rescan of ${path}`);
      }
      assert.match($('status').textContent, /Done/);
      assert.equal(decoded, decodes);
      assert.match($('summary').textContent, /1 games ready/);
      assert.equal($('prepare').textContent, 'Prepare card');
    });
  } finally {
    globalThis.createImageBitmap = originalBitmap;
  }
});

test('drop: request write permission, scan folders, reject files and denied access', async () => {
  for (const outcome of ['granted', 'denied', 'file']) {
    const card = new MemoryFS({ 'A.gb': '' });
    const page = mockPage(card, { permission: outcome });
    await withPage(page, async $ => {
      const drop = $('card-drop');
      assert.equal(typeof drop.ondrop, 'function');
      await drop.ondrop({ preventDefault() {}, dataTransfer: { items: [{
        kind: 'file', getAsFileSystemHandle: async () => outcome === 'file' ? { kind: 'file' } : page.root,
      }] } });
      if (outcome === 'granted') {
        assert.equal(page.permissions(), 1);
        assert.match($('card-name').textContent, /1 games/);
        assert.equal($('prepare').disabled, false);
      } else {
        assert.equal($('prepare').disabled, true);
        assert.match($('status').textContent, outcome === 'file' ? /folder/i : /access|permission/i);
      }
    });
  }
});

test('picker cancellation mentions the drag-and-drop alternative', async () => {
  const page = mockPage(new MemoryFS(), { pickerError: Object.assign(new Error(), { name: 'AbortError' }) });
  await withPage(page, async $ => {
    await $('choose-card').onclick();
    assert.match($('status').textContent, /drag|drop/i);
  });
});

test('the default fetch is called as a plain function, as a browser requires', async () => {
  const original = globalThis.fetch;
  // A browser's fetch throws "Illegal invocation" when it runs as a method of another object.
  globalThis.fetch = function (url) {
    if (this !== undefined && this !== globalThis) throw new TypeError('Illegal invocation');
    return Promise.resolve({ ok: true, arrayBuffer: async () => new Uint8Array(500).buffer });
  };
  try {
    const bytes = await new Downloader().fetchArt('Atari - Lynx', 'A');
    assert.equal(bytes.length, 500);
  } finally {
    globalThis.fetch = original;
  }
});

test('GB-435c: unreadable genre data stops the page before card writes', async () => {
  for (const genreFetch of [async () => { throw Error('offline'); },
    async () => ({ ok: false, status: 404 }),
    async () => ({ ok: true, arrayBuffer: async () => new Uint8Array(8).buffer })]) {
    const card = new MemoryFS({ 'roms/gba/Tetris.gba': '' });
    await withPage(mockPage(card), async $ => {
      await $('choose-card').onclick();
      assert.match($('status').textContent, /genre table could not be read/);
      assert.equal($('prepare').disabled, true);
      assert.deepEqual(card.operations, []);
    }, { genreFetch });
  }
});

test('GB-435c: folder choices show counts, retain signs and save new folders unchecked', async () => {
  const card = new MemoryFS({
    'roms/gba/00 Top 20/A.gba': '', 'roms/gb/Top 20/B.gb': '',
    'roms/gba/Hidden Gems/C.gba': '', 'roms/gba/New/D.gba': '', 'roms/gba/New/F.gba': '', 'roms/gba/New/G.gba': '',
    'roms/gba/Racing/E.gba': '', 'games/folders.txt': '+ Top 20\n- Hidden Gems\n',
    'games/lists/Favorites.txt': 'Lost.gba\n',
  });
  await withPage(mockPage(card), async $ => {
    await $('choose-card').onclick();
    assert.equal($('folder-lists').hidden, false);
    const rows = $('folders').children;
    assert.deepEqual(rows.map(row => row.children[1].textContent),
      [' Hidden Gems · 1 game', ' New · 3 games', ' Top 20 · 2 games']);
    assert.deepEqual(rows.map(row => row.children[0].checked), [false, false, true]);
    rows[0].children[0].checked = true;
    rows[0].children[0].onchange();
    $('download').checked = false;
    await $('prepare').onclick();
    assert.match($('status').textContent, /Done/);
    assert.equal(new TextDecoder().decode(card.files.get('games/folders.txt')),
      '+ Hidden Gems\n- New\n+ Top 20\n');
    assert.equal(new TextDecoder().decode(card.files.get('games/lists/Favorites.txt')), 'Lost.gba\n');
    assert.match($('report').textContent, /Favorites.txt: No game found: Lost.gba/);
  });
});
