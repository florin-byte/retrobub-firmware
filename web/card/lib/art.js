import { LIBRETRO, FOLDERS, ART_LAST, ART_REGIONS, SYSTEMS } from './tables.js';
import { artName, artKey, titleParts, compare, stem, extension, dirname, basename, join } from './rules.js';
import { optionalList, checkAbort, text } from './scan.js';

export function artSystem(game, cores) {
  const core = cores[game.core];
  const tag = core.id === 'Game-Bub.GB' && extension(game.relative) === 'gbc' ? 'GBC' : core.tag;
  return LIBRETRO[`${core.id}|${tag}`] ?? systemOf(core)?.[1] ?? undefined;
}

// Where a console's picture comes from, the first that applies. `files` are the names in
// games/consoles, lower case -> as on the card; `brings` says the core has its own icon.rbi.
//   card: games/consoles/<id>.rbi is there       png: a PNG there is named after the core
//   core: the core brings one                    standard: our picture of its console (name)
//   none: the console shows its general picture
export function consoleSource(core, files, brings) {
  if (files.has(`${core.id}.rbi`.toLowerCase())) return { kind: 'card' };
  const png = [core.id, core.id.split('.').at(-1), core.tag]
    .map(name => files.get(`${name}.png`.toLowerCase())).find(Boolean);
  if (png) return { kind: 'png', name: png };
  if (brings) return { kind: 'core' };
  const name = standardIcon(core);
  return name ? { kind: 'standard', name } : { kind: 'none' };
}

// The standard picture of a core's console: a PNG that is published with this page.
export function standardIcon(core) {
  return systemOf(core)?.[2] ?? null;
}
export const standardUrl = name => new URL(`../icons/${name}.png`, import.meta.url);
export async function readStandard(name, fetcher = globalThis.fetch) {
  const url = standardUrl(name);
  // Opened from a folder (the tests): there is no server to ask.
  if (url.protocol === 'file:') return new Uint8Array(await (await import('node:fs/promises')).readFile(url));
  const response = await fetcher(url.href, { credentials: 'omit' });
  if (!response.ok) throw new Error(`Standard picture unavailable (${response.status})`);
  return new Uint8Array(await response.arrayBuffer());
}

// What a core plays, from its id or name: a row of SYSTEMS.
export function systemOf(core) {
  const plain = value => String(value).toLowerCase().replace(/[^a-z0-9]/g, '');
  const names = [plain(core.id.split('.').at(-1)), plain(core.name)];
  names.push(names[1].replace(/^(sega|nintendo|atari|nec|snk|sony|bandai|commodore|panasonic|mister)/, ''));
  return SYSTEMS.find(([words]) => words.some(word => names.includes(word)));
}

const listingIndexes = new WeakMap();
function listingIndex(names) {
  if (listingIndexes.has(names)) return listingIndexes.get(names);
  const index = { exact: new Set(names), lower: new Map(), keys: new Map(), parts: new Map() };
  for (const name of names) {
    index.lower.set(name.toLowerCase(), name);
    const [base, parts] = titleParts(name);
    const key = artKey(base);
    if (!index.keys.has(key)) index.keys.set(key, []);
    index.keys.get(key).push(name);
    index.parts.set(name, parts);
  }
  listingIndexes.set(names, index);
  return index;
}

export function artChoices(name, names) {
  const wanted = artName(name);
  if (!names.length) return [wanted];
  const index = listingIndex(names);
  if (index.exact.has(wanted)) return [wanted];
  if (index.lower.has(wanted.toLowerCase())) return [index.lower.get(wanted.toLowerCase())];
  const [base, parts] = titleParts(wanted);
  const key = artKey(base);
  let same = [...(index.keys.get(key) ?? [])];
  if (!same.length && key.length >= 6) {
    for (const [candidate, matches] of index.keys) {
      if (candidate.startsWith(key)) same.push(...matches);
    }
  }
  const strip = part => part.replace(/^[()[\]]+|[()[\]]+$/g, '').toLowerCase();
  const own = new Set(parts.map(strip));
  const scores = new Map(same.map(candidate => {
    const tags = index.parts.get(candidate).map(strip);
    const text = tags.join(' ');
    const region = ART_REGIONS.findIndex(value => text.includes(value));
    return [candidate, [Number(ART_LAST.some(value => text.includes(value))),
      -new Set(tags.filter(tag => own.has(tag))).size,
      region < 0 ? ART_REGIONS.length : region, Array.from(candidate).length]];
  }));
  return same.sort((first, second) => {
    const left = scores.get(first);
    const right = scores.get(second);
    for (let index = 0; index < 4; index++) {
      if (left[index] !== right[index]) return left[index] - right[index];
    }
    return compare(first, second);
  });
}

export const isImage = path => ['png', 'jpg', 'jpeg', 'webp'].includes(extension(path));
export async function collectImages(fs, root = '', signal) {
  const images = [];
  async function walk(path) {
    checkAbort(signal);
    const entries = (await optionalList(fs, path)).sort((first, second) => compare(first.name, second.name));
    for (const entry of entries) {
      if (entry.name.startsWith('.')) continue;
      const child = join(path, entry.name);
      if (entry.kind === 'directory') await walk(child);
      else if (entry.kind === 'file' && isImage(child)) images.push(child);
    }
  }
  await walk(root);
  return images.sort(compare);
}

// Keep the first path in Python's code-point order for every matching rule.
export class ImageIndex {
  constructor(paths) {
    this.exact = new Map();
    this.lower = new Map();
    this.pngExact = new Map();
    this.pngLower = new Map();
    this.pngBase = new Map();
    const first = (map, key, path) => { if (!map.has(key)) map.set(key, path); };
    for (const path of paths.filter(isImage).sort(compare)) {
      const name = stem(path);
      first(this.exact, name, path);
      first(this.lower, name.toLowerCase(), path);
      if (extension(path) !== 'png') continue;
      first(this.pngExact, basename(path), path);
      first(this.pngLower, name.toLowerCase(), path);
      first(this.pngBase, titleParts(name)[0].toLowerCase(), path);
    }
  }
  exactImage(name) {
    return this.exact.get(name) ?? this.lower.get(name.toLowerCase());
  }
  findArt(name) {
    const wanted = artName(name);
    return this.pngExact.get(`${wanted}.png`) ?? this.pngLower.get(wanted.toLowerCase())
      ?? this.pngBase.get(titleParts(wanted)[0].toLowerCase());
  }
}
export function exactImage(paths, name) {
  return (paths instanceof ImageIndex ? paths : new ImageIndex(paths)).exactImage(name);
}

export function externalArtIndex(images) {
  const structured = images.some(path => path.includes('/Named_Boxarts/'));
  if (!structured) {
    const index = new ImageIndex(images);
    return (game) => index.exactImage(stem(game.relative)) ?? index.findArt(stem(game.relative));
  }
  const scopes = new Map();
  for (const path of images) {
    const boundary = path.indexOf('/Named_Boxarts/');
    if (boundary < 0) continue;
    const system = path.slice(0, boundary);
    if (!scopes.has(system)) scopes.set(system, []);
    scopes.get(system).push(path);
  }
  const indexes = new Map([...scopes].map(([system, paths]) => [system, new ImageIndex(paths)]));
  return (game, cores) => {
    const index = indexes.get(artSystem(game, cores));
    return index?.exactImage(stem(game.relative)) ?? index?.findArt(stem(game.relative));
  };
}

export function cardArtIndex(fs) {
  const directories = new Map();
  function directory(path) {
    if (!directories.has(path)) {
      directories.set(path, optionalList(fs, path).then(entries => ({
        images: new ImageIndex(entries.filter(entry => entry.kind === 'file')
          .map(entry => join(path, entry.name))),
        folders: entries.filter(entry => entry.kind === 'directory' && entry.name.toLowerCase() === 'imgs')
          .sort((first, second) => compare(first.name, second.name)),
      })));
    }
    return directories.get(path);
  }
  return async game => {
    const root = dirname(game.relative);
    const name = stem(game.relative);
    const entries = await directory(root);
    const choices = [entries.images.exactImage(name)];
    for (const folder of entries.folders) {
      choices.push((await directory(join(root, folder.name))).images.exactImage(name));
    }
    return choices.filter(Boolean);
  };
}

const quote = value => encodeURIComponent(value)
  .replace(/[!'()*]/g, character => `%${character.charCodeAt(0).toString(16).toUpperCase()}`);
export class Downloader {
  constructor({ fetch: fetcher = globalThis.fetch, cache, signal, warn = () => {} } = {}) {
    // Called as a plain function: the browser's fetch refuses to run as a method of another object.
    this.fetch = (...args) => fetcher(...args);
    this.cache = cache;
    this.signal = signal;
    this.warn = warn;
    this.lists = new Map();
    this.listStates = new Map();
    this.apiLimited = false;
    this.rawLimited = false;
    this.storageWarning = false;
  }
  get limited() {
    return this.apiLimited || this.rawLimited;
  }
  warnStorage() {
    if (this.storageWarning) return;
    this.storageWarning = true;
    this.warn('Cover list storage is unavailable or full. Lists cannot be cached for the next run.',
      'storage');
  }
  async request(url) {
    checkAbort(this.signal);
    const signal = AbortSignal.any([...(this.signal ? [this.signal] : []), AbortSignal.timeout(60000)]);
    const response = await this.fetch(url, {
      signal, credentials: 'omit', referrerPolicy: 'no-referrer', redirect: 'error',
    });
    if (!response.ok) {
      const api = url.startsWith('https://api.github.com/');
      if (response.status === 429 || (response.status === 403
        && (api || response.headers?.get('x-ratelimit-remaining') === '0'))) {
        if (api) this.apiLimited = true;
        else this.rawLimited = true;
        this.warn(api
          ? 'GitHub has reached its cover list download limit. Exact-name cover downloads will continue.'
          : 'GitHub has reached its image download limit. Available covers will still be saved.',
        'download-limit');
      }
      const error = new Error(`Cover download failed (${response.status})`);
      error.status = response.status;
      throw error;
    }
    return response;
  }
  listing(system) {
    if (!this.lists.has(system)) this.lists.set(system, this.loadList(system));
    return this.lists.get(system);
  }
  async loadList(system) {
    const state = { read: false, complete: false };
    this.listStates.set(system, state);
    let cached;
    try { cached = await this.cache?.get(system); }
    catch { this.warnStorage(); }
    if (cached && Date.now() - cached.time < 86400000
      && Array.isArray(cached.names) && cached.names.length && !cached.truncated) {
      state.read = true;
      state.complete = true;
      return cached.names;
    }
    if (this.apiLimited) return [];
    try {
      const repo = quote(system.replaceAll(' ', '_'));
      const url = `https://api.github.com/repos/libretro-thumbnails/${repo}/git/trees/master?recursive=1`;
      const data = await (await this.request(url)).json();
      if (!Array.isArray(data.tree)) throw new Error('The cover list could not be read');
      state.read = true;
      state.complete = !data.truncated;
      if (data.truncated) {
        this.warn(`The ${system} cover list is incomplete. Some covers may be missing.`, 'list-incomplete');
      }
      const names = data.tree.filter(entry => typeof entry.path === 'string'
        && entry.path.startsWith('Named_Boxarts/') && entry.path.toLowerCase().endsWith('.png'))
        .map(entry => entry.path.slice(14, -4)).sort(compare);
      if (names.length && !data.truncated) {
        try { await this.cache?.set(system, { time: Date.now(), names }); }
        catch { this.warnStorage(); }
      }
      return names;
    } catch (error) {
      checkAbort(this.signal);
      state.error = error.message;
      this.warn(`${system}: ${error.message}`, 'list-failed');
      return [];
    }
  }
  async fetchArt(system, name) {
    let data;
    for (let read = 0; read < 2; read++) {
      if (this.rawLimited) throw new Error('GitHub image download limit reached');
      const repo = quote(system.replaceAll(' ', '_'));
      const url = `https://raw.githubusercontent.com/libretro-thumbnails/${repo}`
        + `/master/Named_Boxarts/${quote(name + '.png')}`;
      data = new Uint8Array(await (await this.request(url)).arrayBuffer());
      if ((data[0] === 137 && text(data.subarray(1, 4)) === 'PNG') || data.length > 400) return data;
      // A libretro link is a file name, never a URL or a path outside Boxarts.
      name = stem(basename(text(data).trim().replaceAll('\\', '/')));
    }
    return data;
  }
}
