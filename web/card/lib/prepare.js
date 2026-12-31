import { scanCard, checkAbort, optionalRead, optionalList, text, validConsoleId } from './scan.js';
import { NO_THUMB, stem, dirname, basename, join, compare } from './rules.js';
import { cardArtIndex, collectImages, externalArtIndex,
  artChoices, artSystem, consoleSource, standardIcon, readStandard, Downloader } from './art.js';
import { thumbnail, consolePicture } from './images.js';
import { makeIndex, makeThumbs, oldCovers } from './binary.js';
import { notesText, reportTitle, resultOutcome } from './notes.js';
import { foldersText } from './genres.js';
import { listNotices } from './lists.js';

export async function readArt(fs, path) {
  let data;
  for (let read = 0; read < 2; read++) {
    try { data = await fs.read(path); }
    catch (error) {
      if (read > 0 && (error.name === 'NotFoundError' || error.code === 'ENOENT')) {
        throw new Error(`Local cover link target is missing: ${path}`, { cause: error });
      }
      throw error;
    }
    if (!path.toLowerCase().endsWith('.png') || data.length > 400
      || (data[0] === 137 && text(data.subarray(1, 4)) === 'PNG')) return data;
    const name = basename(text(data).trim().replaceAll('\\', '/'));
    if (!name.toLowerCase().endsWith('.png')) return data;
    path = join(dirname(path), name);
  }
  return data;
}

export function reportText(prepared) {
  const { summary, notes, outcome } = prepared;
  return `${outcome.title} ${outcome.message}\n\n`
    + `Games: ${summary.games}\nYour covers: ${summary.own}\nKept covers: ${summary.kept}\n`
    + `Downloaded covers: ${summary.downloaded}\nMissing covers: ${summary.missing}\n`
    + `Console pictures: ${summary.consolesOwn ?? 0} of your own, `
    + `${summary.consolesStandard ?? 0} standard\n\n`
    + `${reportTitle(notes)}\n${notesText(notes)}`;
}

export async function prepareCard(card, {
  scan, external, download = true, redownload = false, decode, fetch, cache, signal,
  progress = () => {}, icons = new Map(), board, genres, folderChoices = new Map(),
} = {}) {
  checkAbort(signal);
  scan ??= await scanCard(card, { signal, progress, genres });
  const cores = scan.cores;
  const games = scan.games.map(game => ({ ...game, thumb: NO_THUMB }));
  const skipped = scan.skipped.map(entry => ({ ...entry }));
  const warnings = [...(scan.warnings ?? [])];
  warnings.push(...await listNotices(card, games));
  const folderStates = new Map(scan.folderStates);
  for (const folder of scan.folders ?? []) {
    folderStates.set(folder.name, folderChoices.get(folder.name) ?? folder.enabled);
  }
  const foldersData = new TextEncoder().encode(foldersText(folderStates));
  const warn = (message, kind) => {
    if (!warnings.some(note => note.message === message && note.kind === kind)) {
      warnings.push({ kind, message });
    }
  };

  // Fail before cover work when a selected console picture or board is invalid.
  const consoles = new Map();
  const made = { own: 0, standard: 0 };
  if (icons.size && !board) throw new Error('Choose a board before preparing console pictures');
  for (const [id, bytes] of icons) {
    checkAbort(signal);
    if (!validConsoleId(id)) {
      warn(`Cannot change console picture for invalid core id: ${JSON.stringify(id)}`, 'console-invalid');
      continue;
    }
    if (!cores.some(core => core.id === id)) throw new Error(`Unknown console: ${id}`);
    // No picture of the user's own: the standard one takes its place, if the console has one.
    // No picture of the user's own: the one the core brings shows again, else the standard one
    // takes its place, if the console has one.
    const brings = bytes === null && !!(await optionalRead(card, `cores/${id}/icon.rbi`));
    const standard = bytes === null && !brings && standardIcon(cores.find(core => core.id === id));
    if (standard) {
      // Without the standard picture the user's own stays: a console is not left without one.
      try { consoles.set(id, consolePicture(await decode(await readStandard(standard, fetch)), ...board)); }
      catch (error) {
        checkAbort(signal);
        warn(`The picture of ${id} was kept: ${error.message}`, 'console-picture');
        continue;
      }
      made.standard++;
      continue;
    }
    consoles.set(id, bytes === null ? null : consolePicture(await decode(bytes), ...board));
    if (bytes) made.own++;
  }

  let previous = new Map();
  const oldIndex = await optionalRead(card, 'games/index.rbg')
    ?? await optionalRead(card, 'games/index.rbg.old');
  const oldThumbs = await optionalRead(card, 'games/thumbs.rbt');
  try { previous = oldCovers(oldIndex, oldThumbs); }
  catch (error) { warn(error.message, 'previous-invalid'); }

  progress({ phase: 'art-scan', done: 0, total: games.length });
  const cardChoices = cardArtIndex(card);
  const externalChoice = externalArtIndex(external ? await collectImages(external, '', signal) : []);
  const downloader = new Downloader({ fetch, cache, signal, warn });

  // Consoles without a picture on the card: a PNG in games/consoles named after the core, as the
  // console's own scan takes it, else the standard picture of the console.
  const files = new Map((await optionalList(card, 'games/consoles'))
    .filter(entry => entry.kind === 'file').map(entry => [entry.name.toLowerCase(), entry.name]));
  for (const core of new Map(cores.map(core => [core.id, core])).values()) {
    checkAbort(signal);
    if (icons.has(core.id) || !validConsoleId(core.id)) continue;
    const brings = !!(await optionalRead(card, `cores/${core.id}/icon.rbi`));
    let from = consoleSource(core, files, brings);
    if (from.kind === 'card' && board) {
      // A picture made for the other board: the console refuses one that is too large and shows a
      // small one small. A standard picture is made again; the user's own is only reported.
      const name = standardIcon(core);
      const mine = await optionalRead(card, `games/consoles/${files.get(`${core.id}.rbi`.toLowerCase())}`);
      const [w, h] = mine?.length >= 8 ? [mine[4] | mine[5] << 8, mine[6] | mine[7] << 8] : [0, 0];
      const other = board[0] === 96 ? [192, 128] : [96, 64];
      let theirs = null;
      if (name && mine && (w > board[0] || h > board[1] || board[0] > 96 && w <= 96 && h <= 64)) {
        try { theirs = consolePicture(await decode(await readStandard(name, fetch)), ...other); }
        catch { checkAbort(signal); }
      }
      if (theirs && theirs.length === mine.length && theirs.every((value, at) => value === mine[at])) {
        from = { kind: 'standard', name };
      } else if (w > board[0] || h > board[1]) {
        warn(`The picture of ${core.name} on the card is too large for this board and the console will not show it. `
          + 'Choose it again, or remove it.', 'console-picture');
      }
    }
    if (!['png', 'standard'].includes(from.kind)) continue;
    if (!board) {
      warn('Choose your board to get console pictures for the consoles that have none.', 'console-board');
      break;
    }
    try {
      const bytes = from.kind === 'png' ? await card.read(`games/consoles/${from.name}`)
        : await readStandard(from.name, fetch);
      consoles.set(core.id, consolePicture(await decode(bytes), ...board));
      made[from.kind === 'png' ? 'own' : 'standard']++;
    } catch (error) {
      checkAbort(signal);
      warn(`No console picture for ${core.name} (${from.name}): ${error.message}`, 'console-picture');
    }
  }
  const downloads = { needed: 0, failed: 0, systems: 0, listsRead: 0 };
  const results = new Array(games.length);
  let cursor = 0;
  let done = 0;
  const localCache = new Map();
  function local(fs, path) {
    const key = `${fs === card ? 'card' : 'external'}:${path}`;
    if (!localCache.has(key)) {
      localCache.set(key, readArt(fs, path).then(decode).then(image => thumbnail(image)));
    }
    return localCache.get(key);
  }
  async function cover(game) {
    const own = (await cardChoices(game)).map(path => [card, path]);
    if (external) own.push([external, externalChoice(game, cores)]);
    for (const [fs, path] of own) {
      if (!path) continue;
      try { return { pixels: await local(fs, path), source: 'own' }; }
      catch (error) {
        checkAbort(signal);
        if (['NotFoundError', 'NotReadableError', 'NotAllowedError'].includes(error.name)
          || ['EIO', 'EACCES', 'ENOENT'].includes(error.code)) throw error;
        skipped.push({ kind: 'cover-invalid', path: game.relative,
          message: `cover unavailable (${path}): ${error.message}` });
      }
    }
    const old = previous.get(game.relative.normalize('NFC'));
    if (old && !redownload) return { pixels: old, source: 'kept' };
    if (download) downloads.needed++;
    const system = artSystem(game, cores);
    if (download && system) {
      let failed = false;
      let absent = false;
      let lastError;
      if (downloader.rawLimited) {
        failed = true;
        lastError = new Error('GitHub image download limit reached');
      } else {
        const names = await downloader.listing(system);
        const state = downloader.listStates.get(system);
        const choices = names.length || !state.complete
          ? artChoices(stem(game.relative), names).slice(0, 4) : [];
        absent = !choices.length && state.complete;
        failed = !state.read;
        for (const name of choices) {
          checkAbort(signal);
          let bytes;
          try {
            bytes = await downloader.fetchArt(system, name);
          } catch (error) {
            checkAbort(signal);
            lastError = error;
            if (error.status !== 404) failed = true;
            else if (state.complete) absent = true;
            continue;
          }
          try {
            return { pixels: thumbnail(await decode(bytes)), source: 'downloaded' };
          } catch (error) {
            checkAbort(signal);
            lastError = error;
          }
        }
      }
      const message = lastError?.message ?? 'The cover list could not be read';
      if (failed) {
        downloads.failed++;
        skipped.push({ kind: 'download-failed', path: game.relative, message });
      } else if (absent) {
        skipped.push({ kind: 'cover-absent', path: game.relative, message: 'no cover with this title' });
      } else {
        skipped.push({ kind: 'cover-invalid', path: game.relative, message });
      }
    }
    return old ? { pixels: old, source: 'kept' } : { source: 'missing' };
  }

  // Bound requests and image decoders; gather in game order for deterministic numbering.
  let failure;
  await Promise.all(Array.from({ length: 3 }, async () => {
    while (cursor < games.length && !failure) {
      const index = cursor++;
      try {
        checkAbort(signal);
        results[index] = await cover(games[index]);
        checkAbort(signal);
        progress({ phase: 'covers', path: games[index].relative, done: ++done, total: games.length });
      } catch (error) { failure ??= error; }
    }
  }));
  if (failure) throw failure;
  checkAbort(signal);
  const pictures = [];
  const seen = new Map();
  const summary = { games: games.length, own: 0, kept: 0, downloaded: 0, missing: 0,
    consolesOwn: made.own, consolesStandard: made.standard };
  results.forEach((result, index) => {
    summary[result.source]++;
    if (!result.pixels) return;
    const key = String.fromCharCode(...result.pixels);
    if (!seen.has(key)) {
      seen.set(key, pictures.length);
      pictures.push(result.pixels);
    }
    games[index].thumb = seen.get(key);
  });
  downloads.systems = downloader.listStates.size;
  downloads.listsRead = [...downloader.listStates.values()].filter(state => state.read).length;
  const notes = [...skipped, ...warnings];
  const result = {
    games, cores, skipped: skipped.sort((first, second) =>
      compare(first.path, second.path) || compare(first.message, second.message)),
    warnings, notes, downloads, outcome: resultOutcome(downloads), summary,
    index: makeIndex(games, cores), thumbs: makeThumbs(pictures), consoles, foldersData,
    folderStates, folders: (scan.folders ?? []).map(folder =>
      ({ ...folder, enabled: folderStates.get(folder.name) })),
  };
  result.report = new TextEncoder().encode(reportText(result));
  checkAbort(signal);
  return result;
}

export async function writePrepared(card, prepared, { signal, progress = () => {} } = {}) {
  checkAbort(signal);
  // The caller disables cancellation once this replacement starts.
  progress({ phase: 'write', done: 0, total: 1 });
  try {
    const entries = await optionalList(card, 'games', { refresh: true });
    for (const entry of entries) {
      if (entry.kind === 'file' && entry.name.toLowerCase().endsWith('.crswap')) {
        await card.remove(`games/${entry.name}`);
      }
    }
    const oldIndex = await optionalRead(card, 'games/index.rbg');
    if (oldIndex) await card.write('games/index.rbg.old', oldIndex);
    await card.remove('games/index.rbg');
    await card.write('games/thumbs.rbt', prepared.thumbs);
    for (const [id, bytes] of prepared.consoles) {
      const path = `games/consoles/${id}.rbi`;
      if (bytes === null) await card.remove(path);
      else await card.write(path, bytes);
    }
    await card.write('games/index-report.txt', prepared.report);
    await card.write('games/folders.txt', prepared.foldersData);
    await card.write('games/index.rbg', prepared.index);
    await card.remove('games/index.rbg.old');
  } catch (cause) {
    throw new Error('Writing to the card stopped. The card may have been removed or may be full or locked. '
      + 'It may now have no game list; the console will show "No game list on the card". '
      + 'Keep this page open, reconnect the card and choose Write again to retry the prepared result.',
    { cause });
  }
  progress({ phase: 'write', done: 1, total: 1 });
}
