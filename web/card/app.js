import { BrowserFS, decodeImage, listingCache } from './lib/browser-fs.js';
import { scanCard, validConsoleId, optionalList, optionalRead } from './lib/scan.js';
import { consoleSource, standardIcon, standardUrl, readStandard } from './lib/art.js';
import { picturePng, consolePicture } from './lib/images.js';
import { prepareCard, writePrepared } from './lib/prepare.js';
import { reportTitle } from './lib/notes.js';

const $ = id => document.getElementById(id);
let cardHandle;
let externalHandle;
let scan;
let controller;
let busy = false;
let writing = false;
let pendingPrepared;
// How long the last preparation took (scan, covers, downloads); shown with the result.
let preparedSeconds = 0;
let pendingCard;
const icons = new Map();
const folderChoices = new Map();
// What games/consoles holds and which cores bring a picture, read when the card is chosen or written.
let consoleFiles = new Map();
let coreIcons = new Set();
// The consoles whose picture on the card is the standard one, not the user's own.
let standardOnCard = new Set();
const pickerSupported = window.isSecureContext && typeof window.showDirectoryPicker === 'function';
const dropSupported = window.isSecureContext && typeof DataTransferItem !== 'undefined'
  && typeof DataTransferItem.prototype.getAsFileSystemHandle === 'function';
const supported = pickerSupported || dropSupported;
if (!supported) {
  $('support').hidden = false;
  $('support').textContent = 'This browser cannot open folders: use Chrome or Edge on a computer. '
    + 'Open this page through localhost or a secure website.';
}
function status(message) {
  $('status').textContent = message;
}
function progress({ phase, path, done, total }) {
  if (total) {
    $('progress').max = total;
    $('progress').value = done;
  } else $('progress').removeAttribute('value');
  if (phase === 'scan') status(`Finding games: ${done} found${path ? ` · ${path}` : ''}`);
  else if (phase === 'art-scan') status('Finding your cover pictures…');
  else if (phase === 'covers') status(`Preparing covers: ${done} of ${total} · ${path}`);
  else status('Writing the game list and covers. Keep the card connected…');
}
function controls(value) {
  busy = value;
  const locked = value || Boolean(pendingPrepared);
  for (const id of ['choose-card', 'choose-covers']) $(id).disabled = locked || !pickerSupported;
  for (const id of ['download', 'redownload', 'board']) $(id).disabled = locked || !supported;
  $('card-drop').setAttribute('aria-disabled', String(locked || !supported));
  $('prepare').disabled = value || !scan;
  $('prepare').textContent = pendingPrepared ? 'Write again' : 'Prepare card';
  for (const input of $('consoles').querySelectorAll('input,button')) {
    input.disabled = locked || !$('board').value || input.dataset?.invalidCore === 'true';
  }
  for (const input of $('folders').querySelectorAll('input')) input.disabled = locked;
}
function friendly(error) {
  if (error.name === 'AbortError') {
    return 'Cancelled. Nothing was written to your card. '
      + 'If the folder picker refused your card, drag its main folder or drive onto the drop area in step 1.';
  }
  if (error.name === 'NotAllowedError' || error.name === 'SecurityError') {
    return 'Folder access was not allowed. Choose the folder again and allow this page to use it.';
  }
  if (error.name === 'NotFoundError' || error.name === 'NotReadableError') {
    return 'The card was removed or a file is no longer available. '
      + 'Reconnect the card and choose it again. Nothing was written.';
  }
  return error.message || 'The card could not be prepared. Reconnect it and try again.';
}
async function readConsoles(fs) {
  consoleFiles = new Map((await optionalList(fs, 'games/consoles', { refresh: true }))
    .filter(entry => entry.kind === 'file').map(entry => [entry.name.toLowerCase(), entry.name]));
  coreIcons = new Set();
  standardOnCard = new Set();
  const same = (first, second) => first.length === second.length && first.every((value, at) => value === second[at]);
  for (const core of new Map(scan.cores.map(core => [core.id, core])).values()) {
    if (await optionalRead(fs, `cores/${core.id}/icon.rbi`)) coreIcons.add(core.id);
    const file = consoleFiles.get(`${core.id}.rbi`.toLowerCase());
    const standard = standardIcon(core);
    if (!file || !standard) continue;
    try {
      const [mine, image] = [await fs.read(`games/consoles/${file}`), await decodeImage(await readStandard(standard))];
      if ([[96, 64], [192, 128]].some(size => same(mine, consolePicture(image, ...size)))) standardOnCard.add(core.id);
    } catch { /* unreadable: treated as the user's own */ }
  }
}
// Where a console's picture comes from now, as consoleSource says, with the picture on the card
// told apart: 'own' or 'standard-card'.
function consoleKind(core) {
  const source = consoleSource(core, consoleFiles, coreIcons.has(core.id));
  if (source.kind === 'card') return { kind: standardOnCard.has(core.id) ? 'standard-card' : 'own' };
  return source;
}
// One sentence on the picture a console has now and what preparing the card will do about it.
function consoleNote(core) {
  const source = consoleKind(core);
  const board = $('board').value ? '' : ' Choose your board above first.';
  return {
    own: 'Your own picture.',
    'standard-card': 'Standard picture.',
    png: `Your picture games/consoles/${source.name} will be used when you prepare the card.${board}`,
    core: 'Picture that comes with the core.',
    standard: `Gets the standard picture when you prepare the card.${board}`,
    none: 'There is no standard picture for this console, so it shows the general one. '
      + 'Choose your own picture to give it one.',
  }[source.kind];
}
// The picture itself, next to the console's name: the one on the card, the one that will be used,
// or the standard one. Nothing is shown when there is none or it cannot be read.
async function consolePreview(image, core, chosen) {
  const show = (bytes, type = '') => {
    if (image.src?.startsWith('blob:')) URL.revokeObjectURL(image.src);
    image.src = typeof bytes === 'string' ? bytes : URL.createObjectURL(new Blob([bytes], { type }));
    image.hidden = false;
  };
  image.hidden = true;
  try {
    if (chosen) return show(chosen);
    const fs = new BrowserFS(cardHandle);
    const source = chosen === null ? { kind: standardIcon(core) ? 'standard' : 'none', name: standardIcon(core) }
      : consoleKind(core);
    if (['own', 'standard-card'].includes(source.kind)) {
      return show(picturePng(await fs.read(`games/consoles/${consoleFiles.get(`${core.id}.rbi`.toLowerCase())}`)), 'image/png');
    }
    if (source.kind === 'core') return show(picturePng(await fs.read(`cores/${core.id}/icon.rbi`)), 'image/png');
    if (source.kind === 'png') return show(await fs.read(`games/consoles/${source.name}`));
    if (source.kind === 'standard') show(standardUrl(source.name).href);
  } catch { /* no preview */ }
}
function showConsoles() {
  const root = $('consoles');
  root.replaceChildren();
  const unique = new Map(scan.cores.map(core => [core.id, core]));
  for (const [id, core] of unique) {
    const valid = validConsoleId(id);
    const row = document.createElement('div');
    row.className = 'console';
    const name = document.createElement('strong');
    name.textContent = core.id === 'Game-Bub.GB' ? 'Game Boy / Game Boy Color' : core.name;
    const image = document.createElement('img');
    image.alt = '';
    image.className = 'preview';
    image.hidden = true;
    consolePreview(image, core);
    const info = document.createElement('small');
    const count = scan.games.filter(game => scan.cores[game.core].id === id).length;
    info.textContent = `${id} · ${count} games`;
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = 'image/png,image/jpeg,image/webp';
    input.setAttribute('aria-label', `Choose your own picture for ${name.textContent}`);
    const label = document.createElement('span');
    label.textContent = 'Choose my own picture: ';
    const note = document.createElement('p');
    note.className = 'hint';
    const own = consoleKind(core).kind === 'own';
    const standard = standardIcon(core);
    note.textContent = valid ? consoleNote(core)
      : 'This core id cannot receive a console picture. Use letters, digits, dot, underscore or hyphen, '
        + 'with no trailing dot.';
    input.onchange = async () => {
      const file = input.files[0];
      if (!file) return;
      try {
        const bytes = new Uint8Array(await file.arrayBuffer());
        await decodeImage(bytes);
        icons.set(id, bytes);
        consolePreview(image, core, bytes);
        note.textContent = `${file.name} will be used when you prepare the card.`;
        keep.hidden = false;
      } catch (error) {
        input.value = '';
        status(friendly(error));
      }
    };
    const remove = document.createElement('button');
    remove.textContent = 'Remove my picture';
    remove.onclick = () => {
      icons.set(id, null);
      input.value = '';
      keep.hidden = false;
      note.textContent = standard
        ? 'Your picture will be replaced by the standard one when you prepare the card.'
        : 'Your picture will be removed when you prepare the card. The console then shows the general one.';
      consolePreview(image, core, null);
    };
    const keep = document.createElement('button');
    keep.textContent = 'Undo';
    keep.hidden = true;
    keep.onclick = () => {
      icons.delete(id);
      input.value = '';
      note.textContent = consoleNote(core);
      consolePreview(image, core);
      keep.hidden = true;
    };
    // Only the user's own picture can be removed; the standard one then takes its place.
    remove.hidden = !own;
    for (const control of [input, remove, keep]) {
      control.setAttribute('data-invalid-core', String(!valid));
      control.disabled = !valid || !$('board').value;
    }
    row.append(image, name, info, label, input, remove, keep, note);
    root.append(row);
  }
}

function showFolders() {
  const root = $('folders');
  root.replaceChildren();
  for (const folder of scan.folders) {
    const label = document.createElement('label');
    const input = document.createElement('input');
    input.type = 'checkbox';
    input.checked = folderChoices.get(folder.name) ?? folder.enabled;
    input.onchange = () => folderChoices.set(folder.name, input.checked);
    const name = document.createElement('span');
    name.textContent = ` ${folder.name} · ${folder.count} ${folder.count === 1 ? 'game' : 'games'}`;
    label.append(input, name);
    root.append(label);
  }
  $('folder-lists').hidden = !scan.folders.length;
}

async function selectCard(handle) {
  controls(true);
  scan = null;
  icons.clear();
  folderChoices.clear();
  $('folder-lists').hidden = true;
  $('result').hidden = true;
  cardHandle = handle;
  controller = new AbortController();
  $('cancel').hidden = false;
  scan = await scanCard(new BrowserFS(handle), { signal: controller.signal, progress });
  const consoles = new Set(scan.cores.map(core => core.id)).size;
  $('card-name').textContent = `${handle.name} · ${scan.games.length} games · ${consoles} consoles`;
  await readConsoles(new BrowserFS(handle));
  showConsoles();
  showFolders();
  status('Card selected. Add pictures if you want, then prepare the card.');
}
function finishSelection() {
  controls(false);
  $('cancel').hidden = true;
  controller = null;
}
$('choose-card').onclick = async () => {
  if (busy || pendingPrepared) return;
  try {
    const handle = await window.showDirectoryPicker({ id: 'retrobub-card', mode: 'readwrite' });
    await selectCard(handle);
  } catch (error) { status(friendly(error)); }
  finally { finishSelection(); }
};
$('card-drop').ondragover = event => {
  event.preventDefault();
  if (event.dataTransfer) event.dataTransfer.dropEffect = busy || pendingPrepared ? 'none' : 'copy';
};
$('card-drop').ondrop = async event => {
  event.preventDefault();
  if (busy || pendingPrepared || !supported) return;
  try {
    const item = [...event.dataTransfer.items].find(entry => entry.kind === 'file');
    if (typeof item?.getAsFileSystemHandle !== 'function') {
      throw new Error('This browser cannot open dropped folders. Use Choose SD card in Chrome or Edge.');
    }
    // Invoke during the drop event, before awaiting anything else.
    const handlePromise = item.getAsFileSystemHandle();
    controls(true);
    const handle = await handlePromise;
    if (handle?.kind !== 'directory') throw new Error('Drop the card folder or drive, rather than a file.');
    const permission = await handle.requestPermission({ mode: 'readwrite' });
    if (permission !== 'granted') {
      throw new Error('Folder access was not allowed. Allow read and write access.');
    }
    await selectCard(handle);
  } catch (error) { status(friendly(error)); }
  finally { finishSelection(); }
};
$('choose-covers').onclick = async () => {
  try {
    externalHandle = await window.showDirectoryPicker({ id: 'retrobub-covers', mode: 'read' });
    $('covers-name').textContent = externalHandle.name;
  } catch (error) {
    if (error.name !== 'AbortError') status(friendly(error));
  }
};
$('board').onchange = () => { controls(busy); if (scan && !icons.size) showConsoles(); };
$('cancel').onclick = () => controller?.abort();
$('prepare').onclick = async () => {
  if (busy) return;
  controls(true);
  $('result').hidden = true;
  $('cancel').hidden = Boolean(pendingPrepared);
  controller = new AbortController();
  try {
    const started = performance.now();
    if (!pendingPrepared) {
      const card = new BrowserFS(cardHandle);
      // Games or core files may have changed since the folder was selected.
      const prepared = await prepareCard(card, {
        external: externalHandle ? new BrowserFS(externalHandle) : null,
        decode: decodeImage, download: $('download').checked, redownload: $('redownload').checked,
        cache: listingCache, signal: controller.signal, progress, icons, folderChoices,
        board: $('board').value === 'rev4' ? [192, 128]
          : $('board').value === 'rev2' ? [96, 64] : undefined,
      });
      controller.signal.throwIfAborted();
      pendingPrepared = prepared;
      pendingCard = card;
      preparedSeconds = (performance.now() - started) / 1000;
    }
    const writeStarted = performance.now();
    writing = true;
    $('cancel').hidden = true;
    await writePrepared(pendingCard, pendingPrepared, { signal: controller.signal, progress });
    scan = pendingPrepared;
    pendingPrepared = null;
    pendingCard = null;
    icons.clear();
    folderChoices.clear();
    await readConsoles(new BrowserFS(cardHandle));
    showConsoles();
    showFolders();
    const summary = scan.summary;
    $('summary').textContent = `${summary.games} games ready. Covers: ${summary.own} yours, `
      + `${summary.kept} kept, ${summary.downloaded} downloaded, ${summary.missing} missing. `
      + `Console pictures: ${summary.consolesOwn} yours, ${summary.consolesStandard} standard. `
      + `Prepared in ${Math.round(preparedSeconds)} s, written in `
      + `${Math.round((performance.now() - writeStarted) / 1000)} s.`;
    $('report').textContent = new TextDecoder().decode(scan.report);
    $('report-title').textContent = reportTitle(scan.notes);
    $('result-title').textContent = scan.outcome.title;
    $('result').className = scan.outcome.warning ? 'warning' : '';
    $('result-message').textContent = scan.outcome.message;
    $('result').hidden = false;
    status(`${scan.outcome.title} ${scan.outcome.message}`);
  } catch (error) { status(friendly(error)); }
  finally {
    writing = false;
    controller = null;
    $('cancel').hidden = true;
    controls(false);
  }
};
window.addEventListener('beforeunload', event => {
  if (busy || writing || pendingPrepared) {
    event.preventDefault();
    event.returnValue = '';
  }
});
controls(false);
