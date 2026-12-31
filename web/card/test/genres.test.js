import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, mkdtemp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { genreKey, genreHash, readGenres, readOwnGenres, gameGenres, loadGenres, readFolders, foldersText, foundFolders } from '../lib/genres.js';
import { missingLines } from '../lib/lists.js';
import { scanCard } from '../lib/scan.js';
import { prepareCard, writePrepared } from '../lib/prepare.js';
import { NodeFS } from './node-fs.js';
import { PYTHON } from './decode.js';

const bytes = new Uint8Array(await readFile(new URL('../lib/genres.rbn', import.meta.url)));
const genres = readGenres(bytes);
const core = { id: 'Game-Bub.GBA', tag: 'GBA' };
const enc = new TextEncoder();
const decode = data => new TextDecoder().decode(data);

test('shared genre keys, hashes and packed genres used by Python and firmware', async () => {
  const cases = JSON.parse(await readFile(new URL('../../../scripts/rev2/tests/genre_keys.json', import.meta.url)));
  assert(cases.length >= 60);
  assert.equal(genreHash(''), 0x811c9dc5);
  assert.equal(genreHash('hello'), 0x4f9f2cab);
  for (const entry of cases) {
    assert.equal(genreKey(entry.filename), entry.key, entry.filename);
    assert.equal(genreHash(entry.key), entry.hash, entry.filename);
    assert.deepEqual(gameGenres(entry.filename, core, genres), [entry.genres, entry.arcade], entry.filename);
  }
  assert.equal(genreKey('Dr. Mario (USA)', false), 'drmario');
  assert.equal(genreKey('Addams Family, The (World)', false), 'addamfamily');
  assert.equal(genreKey('Game v1.2', false), 'game');
});

test('the title comes before the folder, and your own genres before both', () => {
  const title = (value, flags = 2) => new Map([[genreHash('game'), [value, flags]]]);
  const none = new Map();
  const genre = (path, table = none, own = none) => gameGenres(path, core, table, own);
  assert.deepEqual(genre('roms/gba/Racing/Game.gba', title(6)), [6, 0]);
  assert.deepEqual(genre('roms/gba/Racing/Game.gba', title(0)), [0x78, 0]);
  assert.deepEqual(genre('roms/gba/Racing/Game.gba', title(0, 3)), [0, 1]);
  assert.deepEqual(genre('roms/gba/Arcade Classics/Game.gba', title(8)), [8, 1]);
  assert.deepEqual(genre('roms/gba/Top 20/Racing/Game.gba'), [0, 0]);
  assert.deepEqual(genre('roms/gb/Racing/Game.gba'), [0, 0]);
  assert.deepEqual(genre('roms/gba/Game/CD1.CUE', title(6)), [6, 0]);
  assert.deepEqual(genre('roms/gba/Game/CD1.gba', title(6)), [0, 0]);
  assert.deepEqual(genre('roms/gba/CD1.cue', new Map([[genreHash('gba'), [6, 2]]])), [0, 0]);
  const own = readOwnGenres(new Uint8Array(Buffer.concat([
    Buffer.from('\ufeff# mine\r\nGame (USA).gba = Puzzle, arcade classics\r\nDr. Mario=beat em up,RPG,Music\nNothing = Cooking\nbroken '),
    Buffer.from([255]), Buffer.from(' = RPG\nQuiet=Other\nno genre\n' + 'x'.repeat(512) + '=RPG\n')])));
  assert.deepEqual(own, new Map([[genreHash('game'), [6, 1]], [genreHash('drmario'), [0x4a, 0]], [genreHash('quiet'), [0, 0]]]));
  assert.deepEqual(genre('roms/gba/Racing/Game.gba', title(9), own), [6, 1]);
  assert.deepEqual(genre('roms/gba/Racing/Quiet.gba', none, own), [0, 0]);
});

test('genre loading uses the module version and rejects missing or damaged tables', async () => {
  const versioned = await import('../lib/genres.js?v=2.3.4');
  assert.match(versioned.genresURL.href, /\/lib\/genres\.rbn\?v=2\.3\.4$/);
  assert.deepEqual(await versioned.loadGenres(async url => {
    assert.equal(url, versioned.genresURL.href);
    return { ok: true, arrayBuffer: async () => bytes.buffer };
  }), genres);
  for (const fetcher of [async () => { throw Error('offline'); }, async () => ({ ok: false, status: 404 }),
    async () => ({ ok: true, arrayBuffer: async () => new Uint8Array(8).buffer })]) {
    await assert.rejects(loadGenres(fetcher), /genre table could not be read/);
  }
  assert.throws(() => readGenres(bytes.slice(0, -1)), /invalid size/);
  const unordered = bytes.slice();
  unordered.set(unordered.subarray(8, 12), 12);
  assert.throws(() => readGenres(unordered), /not sorted/);
});

test('user lists resolve moved, unique, folder, search, BOM and old numbered paths without writes', () => {
  const games = [
    { relative: 'roms/gba/New/Game.gba', title: 'The Game: Two' },
    { relative: 'roms/gbc/A/Same.gbc', title: 'One' },
    { relative: 'roms/gbc/B/Same.gbc', title: 'Two' },
    { relative: 'roms/gb/Pokémon.gb', title: 'Pokemon' },
  ];
  const content = '\ufeff# comment\r\n E:\\ROMS\\gba\\New\\Game.gba \r\nGame.gba\nroms/old/Game.gba\n'
    + '/roms/GBC/a/\nsearch: game-two\n12\troms/gbc/A/Same.gbc\nroms/gb/Pokémon.gb\n'
    + 'Same.gbc\nroms/no/\nsearch: absent\nLost.gba\n';
  assert.deepEqual(missingLines(content, games), ['Same.gbc', 'roms/no/', 'search: absent', 'Lost.gba']);
  assert.deepEqual(missingLines('# comment\n'.repeat(600) + 'Game.gba\n'.repeat(500) + 'Lost.gba', games), []);
  assert.deepEqual(missingLines('X'.repeat(513), games), ['X'.repeat(513)]);
});

test('folders: a few games, a long name or too many of them never stop the page', () => {
  const games = [];
  const add = (folder, count) => { for (let i = 0; i < count; i++) games.push({ relative: `roms/gba/${folder}/${i}.gba`, core: 0 }); };
  add('One game', 1);
  add('é'.repeat(21), 5);
  for (let i = 0; i < 40; i++) add(`Folder ${String.fromCharCode(65 + i)}`, 3 + i);
  const found = foundFolders(games, [core], new Map([['One game', true]]));
  assert.equal(found.length, 32);
  assert.deepEqual(found.find(f => f.name === 'One game'), { name: 'One game', count: 1, enabled: true });
  // Those with the most games are kept.
  assert.equal(Math.min(...found.filter(f => f.name !== 'One game').map(f => f.count)), 12);
  const text = Array.from({ length: 40 }, (_, i) => `+ ${i}\n`).join('') + `- 3\n+ ${'é'.repeat(21)}\n`;
  const states = readFolders(text);
  assert.deepEqual([states.size, states.get('3'), states.get('31'), states.has('32')], [32, false, true, false]);
  assert.equal(foldersText(states).split('\n').length, 33);
});

test('generated card: Python CLI and page write identical index bytes, genres and folder choices', async () => {
  const root = await mkdtemp(join(tmpdir(), 'gb435c-'));
  const card = new NodeFS(root);
  for (const path of ['roms/gba/Racing/Mario Kart - Super Circuit (USA).gba',
    'roms/gba/RPG/Unknown.gba', 'roms/gba/00 Top 20/Tetris (World).gba',
    'roms/gb/Top 20/Super Mario Land (World).gb', 'roms/gba/Hidden Gems/Other.gba',
    'roms/gba/mbc1/Other.gba', 'roms/gba/Platformers/sub/Unknown.gba']) await card.write(path, enc.encode(''));
  await card.write('games/folders.txt', enc.encode('- Hidden Gems\n+ Top 20\n- mbc1\n+ Old\n'));
  await card.write('roms/gba/Pac-Man.gba', enc.encode(''));
  await card.write('games/genres.txt', enc.encode('Unknown = Music, Arcade Classics\n'));
  const list = enc.encode('# mine\nroms/gba/RPG/Unknown.gba\nLost.gba\nsearch: absent\n');
  await card.write('games/lists/Favorites.txt', list);
  const scan = await scanCard(card, { genres });
  assert.deepEqual(scan.folders, [
    { name: 'Hidden Gems', count: 1, enabled: false }, { name: 'Top 20', count: 2, enabled: true },
    { name: 'mbc1', count: 1, enabled: false },
  ]);
  const prepared = await prepareCard(card, { scan, download: false });
  assert.deepEqual(prepared.games.filter(game => game.arcade).map(game => game.title), ['Pac-Man', 'Unknown', 'Unknown']);
  assert.match(decode(prepared.report), /games\/lists\/Favorites.txt: No game found: Lost.gba/);
  assert.match(decode(prepared.report), /No game found: search: absent/);
  await writePrepared(card, prepared);
  const pageIndex = await card.read('games/index.rbg');
  const pageFolders = await card.read('games/folders.txt');
  const result = spawnSync(PYTHON, [fileURLToPath(new URL('../../../scripts/rev2/make_games_index.py', import.meta.url)),
    root, '--folders'], { encoding: 'utf8' });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.deepEqual(await card.read('games/index.rbg'), pageIndex);
  assert.deepEqual(await card.read('games/folders.txt'), pageFolders);
  assert.deepEqual(await card.read('games/lists/Favorites.txt'), list);
  const chosen = await prepareCard(card, { genres, download: false, folderChoices: new Map([['Hidden Gems', true]]) });
  await writePrepared(card, chosen);
  assert.equal(readFolders(decode(await card.read('games/folders.txt'))).get('Hidden Gems'), true);
  assert.deepEqual(await card.read('games/lists/Favorites.txt'), list);
});
