import { FOLDERS } from './tables.js';
import { compare } from './rules.js';

// Keep these rules identical to scripts/rev2/make_games_index.py and LISTS.md.
export const genreNames = ['Platformer', 'Action', 'Adventure', 'RPG', 'Strategy', 'Puzzle', 'Racing', 'Sports', 'Fighting',
  "Beat 'em up", 'Shooter', 'Simulation', 'Pinball', 'Board & cards', 'Music', 'Arcade Classics'];
const ARCADE = 16;
// What an entry of the table is for.
const IS_ARCADE = 1, WHOLE = 2, START = 4, TITLE = 8;
const roman = { ii: '2', iii: '3', iv: '4', vi: '6', vii: '7', viii: '8', ix: '9', xi: '11', xii: '12', xiii: '13' };
const folderRules = [['arcade classic', [ARCADE]], ['platform', [1]], ['puzzle', [6]], ['shooter', [11]], ['rpg', [4, 5]],
  ['racing', [8, 7]], ['fighting', [9, 10]], ['pinball', [13]], ['action adventure', [2, 3]]];
const dropped = ['the', 'a', 'an', 'version'];
const copies = ['demo', 'hack', 'test', 'probe', 'beta', 'proto', 'prototype', 'english', 'disc', 'disk', 'cd', 'unl', '32x', 'jap'];
const prefixes = ['classic nes series', 'classic nes', 'famicom mini', 'disney pixar', 'disneys', 'disney'].map(p => p.split(' '));
const discs = ['cue', 'chd', 'gdi', 'bin', 'iso', 'ccd', 'cdi', 'img'];

function fileStem(name) {
  name = name.split('/').at(-1);
  return name.includes('.') ? name.slice(0, name.lastIndexOf('.')) : name;
}
// The words of a title: as written, as in the key, and the part of the title each is in.
function genreWords(name) {
  name = name.normalize('NFKD').replace(/[^\x00-\x7f]/g, '').toLowerCase()
    .replace(/[\(\[][^\n]*?[\)\]]/g, '').split(' # ')[0]
    .replace(/^[0-9]{3} (?=[a-z])/, '').split(/\bv?[0-9]\.[0-9]+\b/, 1)[0].replaceAll("'", '');
  const result = [];
  name.split(/ [-~/] |[:_] /).forEach((text, part) => {
    let found = text.match(/[a-z0-9]+|&/g) ?? [];
    const prefix = prefixes.find(p => p.every((word, i) => found[i] === word));
    if (prefix) found = found.slice(prefix.length);
    for (let word of found) {
      if (word === '&') word = 'and';
      const key = dropped.includes(word) ? '' : (Object.hasOwn(roman, word) ? roman[word] : word).replaceAll('s', '');
      if (key) result.push({ word, key, part });
    }
  });
  return result;
}
export const genreKey = (name, filename = true) => genreWords(filename ? fileStem(name) : name).map(w => w.key).join('');
export function genreHash(key) {
  let hash = 2166136261;
  for (const char of key) hash = Math.imul(hash ^ char.charCodeAt(0), 16777619) >>> 0;
  return hash;
}
export function readGenres(bytes) {
  if (bytes.length < 8 || new TextDecoder().decode(bytes.subarray(0, 4)) !== 'RBN2') {
    throw new Error('The genre table could not be read');
  }
  const data = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const count = data.getUint32(4, true);
  if (bytes.length !== 8 + count * 6) throw new Error('The genre table has an invalid size');
  const table = new Map();
  let last = -1;
  for (let i = 0; i < count; i++) {
    const hash = data.getUint32(8 + i * 4, true);
    if (hash <= last) throw new Error('The genre table is not sorted');
    table.set(hash, [bytes[8 + count * 4 + i], bytes[8 + count * 5 + i]]);
    last = hash;
  }
  return table;
}
const digits = text => /^[0-9]+$/.test(text);
// The genres and flags of a title, or nothing: LISTS.md, "Finding a title".
export function matchTitle(name, table) {
  let words = genreWords(name);
  const text = list => list.map(w => w.key).join('');
  const find = (list, flag) => {
    const entry = list.length ? table.get(genreHash(text(list))) : undefined;
    return entry && entry[1] & flag ? entry : undefined;
  };
  let entry = find(words, WHOLE);
  if (!entry && words.length === 1) {
    entry = table.get(genreHash('!' + words[0].word));
    if (entry && !(entry[1] & WHOLE)) entry = undefined;
  }
  if (entry) return entry;
  // Words that say what kind of copy it is, and the number of the disc.
  while (words.length) {
    const last = words.at(-1);
    if (copies.includes(last.word) || /^(disc|disk|cd)[0-9]+$/.test(last.word)
      || words.length > 1 && digits(last.key) && ['disc', 'disk', 'cd'].includes(words.at(-2).word)) words = words.slice(0, -1);
    else break;
  }
  entry = find(words, WHOLE);
  // A number after a title: the next game of the same kind.
  if (!entry && words.length > 1 && digits(words.at(-1).key)) entry = find(words.slice(0, -1), TITLE);
  if (entry) return entry;
  // "2 Games in 1 - ": what follows is the name.
  const inOne = [1, 2].find(i => i + 2 < words.length && digits(words[0].word) && words[i].word === 'in' && words[i + 1].word === '1');
  if (inOne) words = words.slice(inOne + 2);
  // One part of the name, the longest first. The first one is mostly the name of a series: only
  // one whose games are alike says something.
  const parts = [...new Set(words.map(w => w.part))].map(part => words.filter(w => w.part === part));
  if (parts.length > 1) {
    for (const part of [...parts].sort((a, b) => text(b).length - text(a).length)) {
      entry = text(part).length >= 7 ? find(part, part === parts[0] ? START : WHOLE) : undefined;
      if (entry) return entry;
    }
  }
  // The start of a series.
  for (let n = words.length; n > 0; n--) {
    entry = find(words.slice(0, n), START);
    if (entry) return entry;
  }
  // Two names with "and" between them.
  if (words.some(w => w.word === 'and')) {
    const names = [[]];
    for (const word of words) word.word === 'and' ? names.push([]) : names.at(-1).push(word);
    for (const part of names) {
      entry = text(part).length >= 7 ? find(part, TITLE) : undefined;
      if (entry) return entry;
    }
  }
  return undefined;
}
export const genresURL = new URL('./genres.rbn', import.meta.url);
genresURL.search = new URL(import.meta.url).search;
export async function loadGenres(fetcher = globalThis.fetch) {
  try {
    const response = await fetcher(genresURL.href);
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return readGenres(new Uint8Array(await response.arrayBuffer()));
  } catch (cause) {
    throw new Error('The genre table could not be read. Reload this page and try again. Nothing was written.', { cause });
  }
}
export const folderGenres = name => folderRules.find(([word]) => name.toLowerCase().includes(word))?.[1] ?? [];
// Whether a folder with this name is the console's: "Mega Drive" is "megadrive". A core without
// folder names of its own has the folder named as the last part of its id.
const folderWord = text => text.replace(/[^A-Za-z0-9]/g, '').toLowerCase();
export function isCoreFolder(name, core) {
  const word = folderWord(name);
  return word !== '' && (FOLDERS[core.tag] ?? [folderWord(core.id.split('.').at(-1))]).includes(word);
}
// The place of the console's own folder in the path, or -1.
const coreFolder = (parts, core) => parts.slice(0, -1).findIndex(part => isCoreFolder(part, core));
export function gameFolder(relative, core) {
  const parts = relative.split('/'), at = coreFolder(parts, core);
  return at >= 0 && at + 2 < parts.length ? parts[at + 1] : '';
}
// The user's own genres, /games/genres.txt: the bytes of a line and the lines that are used.
const GENRE_LINE = 512, GENRE_LINES = 500;
const plain = text => text.replaceAll('&', 'and').replace(/[^A-Za-z0-9]/g, '').toLowerCase();
const genreIds = new Map([...genreNames.map((name, i) => [plain(name), i + 1]), ['other', 0]]);
export function readOwnGenres(bytes) {
  const own = new Map();
  let count = 0;
  for (let from = 0; from < bytes.length;) {
    let to = bytes.indexOf(10, from);
    if (to < 0) to = bytes.length;
    let raw = bytes.subarray(from, to);
    from = to + 1;
    if (raw.at(-1) === 13) raw = raw.subarray(0, -1);
    let line;
    try { line = new TextDecoder('utf-8', { fatal: true }).decode(raw).trim(); } catch { continue; }
    const equals = line.lastIndexOf('=');
    if (raw.length > GENRE_LINE || line.startsWith('#') || equals < 0 || count === GENRE_LINES) continue;
    const ids = line.slice(equals + 1).split(',').map(genre => genreIds.get(plain(genre)));
    const key = genreKey(line.slice(0, equals).trim().replace(/\.[A-Za-z0-9]{1,4}$/, ''), false);
    if (ids.includes(undefined) || !key) continue;
    count++;
    const kinds = ids.filter(id => id && id !== ARCADE);
    own.set(genreHash(key), [(kinds[0] ?? 0) | ((kinds[1] ?? 0) << 4), ids.includes(ARCADE) ? IS_ARCADE : 0]);
  }
  return own;
}
// Bytes 71 and 76 of the record of a game: LISTS.md, "The genre of a game".
export function gameGenres(relative, core, table, own = new Map()) {
  const stem = fileStem(relative), ownOf = name => own.get(genreHash(genreKey(name, false)));
  if (ownOf(stem)) return ownOf(stem);
  let entry = matchTitle(stem, table);
  const parts = relative.split('/');
  if (!entry && discs.includes(relative.split('.').at(-1).toLowerCase())) {
    // A disc with a name that says nothing, in a folder of its own.
    const at = coreFolder(parts, core);
    if (at >= 0 && at < parts.length - 2) entry = ownOf(parts.at(-2)) ?? matchTitle(parts.at(-2), table);
  }
  let [genres, arcade] = entry ?? [0, 0];
  arcade &= IS_ARCADE;
  const folder = folderGenres(gameFolder(relative, core));
  if (folder[0] === ARCADE) arcade = IS_ARCADE;
  else if (!genres && !arcade && folder.length) genres = folder[0] | ((folder[1] ?? 0) << 4);
  return [genres, arcade];
}
// The lines of folders.txt, the bytes of a name, and the games a folder has to have to be offered:
// discs often have a folder for each game.
const FOLDERS_MAX = 32, FOLDER_NAME = 40, FOLDER_GAMES = 3;
const fits = name => new TextEncoder().encode(name).length <= FOLDER_NAME;
export const folderName = name => name.replace(/^[0-9]+\s*/, '').trim();
export function readFolders(text) {
  const states = new Map();
  for (const line of text.replace(/^\ufeff/, '').split(/\r?\n/)) {
    const match = /^\s*([+-])\s+(.+?)\s*$/.exec(line);
    if (!match) continue;
    if (fits(match[2]) && (states.has(match[2]) || states.size < FOLDERS_MAX)) states.set(match[2], match[1] === '+');
  }
  return states;
}
export function foundFolders(games, cores, states) {
  const counts = new Map();
  for (const game of games) {
    const raw = gameFolder(game.relative, cores[game.core]);
    const name = folderName(raw);
    if (name && !folderGenres(raw).length) counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  // Those with the most games first where there is no room for all.
  const fresh = [...counts].filter(([name, count]) => !states.has(name) && count >= FOLDER_GAMES && fits(name))
    .sort(([a, m], [b, n]) => n - m || compare(a, b)).slice(0, FOLDERS_MAX - states.size).map(([name]) => name);
  return [...counts].filter(([name]) => states.has(name) || fresh.includes(name)).sort(([a], [b]) => compare(a, b))
    .map(([name, count]) => ({ name, count, enabled: states.get(name) ?? false }));
}
export function foldersText(states) {
  return [...states].sort(([a], [b]) => compare(a, b)).map(([name, enabled]) => `${enabled ? '+' : '-'} ${name}\n`).join('');
}
