import { NEVER_GAMES } from './tables.js';
import { compare, keyName, extension, join, NO_THUMB, setTitles } from './rules.js';
import { loadGenres, gameGenres, readOwnGenres, isCoreFolder, readFolders, foundFolders } from './genres.js';

const tags = Object.fromEntries(['GB', 'GBA', 'SMS', 'GG', 'Lynx', 'MD', 'SNES', 'NES',
  'Saturn', 'Jaguar', 'Dreamcast'].map((name, index) => [`${index < 2 ? 'Game' : 'Retro'}-Bub.${name}`,
  ['GB', 'GBA', 'SMS', 'GG', 'LYNX', 'MD', 'SNES', 'NES', 'SAT', 'JAG', 'DC'][index]]));
export const checkAbort = signal => signal?.throwIfAborted();
export const text = bytes => new TextDecoder().decode(bytes);
export const validConsoleId = id => typeof id === 'string' && /^[A-Za-z0-9._-]+$/.test(id)
  && !id.endsWith('.');

export async function optionalRead(fs, path) {
  try { return await fs.read(path); }
  catch (error) {
    if (error.name === 'NotFoundError' || error.code === 'ENOENT') return null;
    throw error;
  }
}
export async function optionalList(fs, path, options) {
  try { return await fs.list(path, options); }
  catch (error) {
    if (error.name === 'NotFoundError' || error.code === 'ENOENT') return [];
    throw error;
  }
}

export async function readCores(fs, signal, warnings = []) {
  const cores = [
    { id: 'Game-Bub.GB', name: 'Game Boy', tag: 'GB', extensions: ['gb'] },
    { id: 'Game-Bub.GB', name: 'Game Boy Color', tag: 'GBC', extensions: ['gbc'] },
    { id: 'Game-Bub.GBA', name: 'Game Boy Advance', tag: 'GBA', extensions: ['gba'] },
  ];
  const folders = (await optionalList(fs, 'cores')).sort((first, second) => compare(first.name, second.name));
  for (const folder of folders) {
    checkAbort(signal);
    if (folder.kind !== 'directory' || folder.name.startsWith('.')) continue;
    const root = `cores/${folder.name}`;
    const bytes = await optionalRead(fs, `${root}/core.json`);
    let metadata;
    try {
      if (!bytes) throw new Error('file is missing');
      metadata = JSON.parse(text(bytes)).metadata;
      if (!metadata || typeof metadata.id !== 'string' || typeof metadata.name !== 'string') {
        throw new Error('metadata.id and metadata.name must be strings');
      }
    } catch (error) {
      warnings.push({ kind: 'core-invalid', path: `${root}/core.json`, message: error.message });
      continue;
    }
    const { id, name } = metadata;
    if (['Game-Bub.GB', 'Game-Bub.GBA'].includes(id)) continue;
    if (!/^[\x00-\x7f]{1,31}$/.test(id) || /[/\\]/.test(id) || id === '.' || id === '..') {
      warnings.push({ kind: 'core-invalid', path: `${root}/core.json`,
        message: `invalid core id ${JSON.stringify(id)}; no console picture` });
      continue;
    }
    const files = await optionalRead(fs, `${root}/files.json`);
    const extensions = new Set((files ? JSON.parse(text(files)).files : [])
      .filter(file => file.id === 0 && file.user_selected === true)
      .flatMap(file => (file.extensions ?? []).map(value => value.toLowerCase().replace(/^\.+/, ''))));
    if (!validConsoleId(id)) {
      warnings.push({ kind: 'console-invalid', path: root,
        message: `Cannot change console picture for invalid core id: ${JSON.stringify(id)}` });
    }
    cores.push({ id, name, tag: tags[id] ?? id.split('.').at(-1).slice(0, 4).toUpperCase(),
      extensions: [...extensions] });
  }
  if (cores.length > 64) throw new Error('More than 64 core entries');
  return cores;
}

export function cueFiles(bytes) {
  return new Set([...text(bytes).matchAll(/^\s*FILE\s+(?:"([^"]+)"|(\S+))/gim)]
    .map(match => keyName((match[1] || match[2]).split(/[\\/]/).at(-1))));
}

export async function scanGames(fs, cores, { signal, progress = () => {} } = {}) {
  const extensions = new Map();
  const games = [];
  const skipped = [];
  cores.forEach((core, index) => core.extensions.filter(value => !NEVER_GAMES.includes(value))
    .forEach(value => {
      if (!extensions.has(value)) extensions.set(value, []);
      extensions.get(value).push(index);
    }));
  async function containsGames(root) {
    checkAbort(signal);
    for (const entry of await fs.list(root)) {
      if (entry.name.startsWith('.')) continue;
      if (entry.kind === 'file' && extensions.has(extension(entry.name))) return true;
      if (entry.kind === 'directory' && await containsGames(join(root, entry.name))) return true;
    }
    return false;
  }
  async function walk(root) {
    checkAbort(signal);
    progress({ phase: 'scan', path: root, done: games.length });
    const entries = (await fs.list(root)).filter(entry => !entry.name.startsWith('.'))
      .sort((first, second) => compare(first.name, second.name));
    const files = entries.filter(entry => entry.kind === 'file');
    const discData = new Set();
    let unreadable = false;
    for (const file of files.filter(entry => extension(entry.name) === 'cue')) {
      let names;
      try { names = cueFiles(await fs.read(join(root, file.name))); }
      catch (error) {
        if (error.name !== 'NotReadableError' && !['EIO', 'EACCES'].includes(error.code)) throw error;
        names = new Set();
      }
      names.forEach(name => discData.add(name));
      unreadable ||= !names.size;
    }
    for (const file of files) {
      checkAbort(signal);
      const suffix = extension(file.name);
      const relative = join(root, file.name);
      if (!extensions.has(suffix)) continue;
      if (['bin', 'iso'].includes(suffix) && (unreadable || discData.has(keyName(file.name)))) {
        skipped.push({ kind: unreadable ? 'cue-unreadable' : 'disc-data', path: relative,
          message: unreadable ? 'disc data: folder contains a .cue that could not be read'
            : 'disc data: named by a .cue' });
        continue;
      }
      let choices = extensions.get(suffix);
      if (choices.length > 1) {
        for (const parent of root.split('/').reverse()) {
          const matches = choices.filter(index => isCoreFolder(parent, cores[index]));
          if (matches.length) {
            choices = matches;
            break;
          }
        }
      }
      if (choices.length !== 1) {
        skipped.push({ kind: 'ambiguous', path: relative, message: `ambiguous extension: ${suffix}` });
        continue;
      }
      if (new TextEncoder().encode(relative.normalize('NFC')).length > 255) {
        skipped.push({ kind: 'path-long', path: relative, message: 'path exceeds 255 bytes' });
        continue;
      }
      games.push({ relative, core: choices[0], thumb: NO_THUMB });
    }
    for (const folder of entries.filter(entry => entry.kind === 'directory')) {
      const lower = folder.name.toLowerCase();
      const child = join(root, folder.name);
      if (['cores', 'games', 'settings', 'cheats'].includes(lower) || lower.startsWith('system')) {
        if (root && await containsGames(child)) {
          skipped.push({ kind: 'folder-skipped', path: child,
            message: 'skipped folder: reserved name, contains game files (same rule as the script)' });
        }
      } else await walk(child);
    }
  }
  await walk('');
  setTitles(games, cores);
  return { cores, games, skipped };
}

export async function scanCard(fs, options = {}) {
  const genres = options.genres ?? await loadGenres();
  const warnings = [];
  const cores = await readCores(fs, options.signal, warnings);
  const scan = await scanGames(fs, cores, options);
  const own = readOwnGenres(await optionalRead(fs, 'games/genres.txt') ?? new Uint8Array());
  for (const game of scan.games) [game.genres, game.arcade] = gameGenres(game.relative, cores[game.core], genres, own);
  const folderStates = readFolders(text(await optionalRead(fs, 'games/folders.txt') ?? new Uint8Array()));
  return { ...scan, warnings, folderStates, folders: foundFolders(scan.games, cores, folderStates) };
}
