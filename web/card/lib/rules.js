import { SERIES, CASEFOLD, COMBINING } from './tables.js';
export const NO_THUMB = 0xffffffff;
export const compare = (first, second) => {
  // Python compares Unicode code points, not UTF-16 code units or locale collation.
  let left = 0;
  let right = 0;
  while (left < first.length && right < second.length) {
    const leftPoint = first.codePointAt(left);
    const rightPoint = second.codePointAt(right);
    if (leftPoint !== rightPoint) return leftPoint - rightPoint;
    left += leftPoint > 0xffff ? 2 : 1;
    right += rightPoint > 0xffff ? 2 : 1;
  }
  return (left < first.length ? 1 : 0) - (right < second.length ? 1 : 0);
};
export const keyName = text => Array.from(text.normalize('NFC'), c => CASEFOLD[c] ?? c.toLowerCase()).join('');
export const asciiText = text => Array.from(text.normalize('NFKD')).filter(c => !COMBINING.has(c))
  .map(c => c >= ' ' && c <= '~' ? c : '?').join('');
export const basename = path => path.split('/').at(-1);
export const extension = path => { const name = basename(path), i = name.lastIndexOf('.'); return i > 0 && i < name.length - 1 ? name.slice(i + 1).toLowerCase() : ''; };
export const stem = path => { const name = basename(path), ext = extension(path); return ext ? name.slice(0, -ext.length - 1) : name; };
export const dirname = path => path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '';
export const join = (a, b) => a ? `${a}/${b}` : b;
export function titleParts(text) {
  const parts = [];
  for (;;) {
    const match = /\s*(\([^()]*\)|\[[^\[\]]*\])\s*$/.exec(text);
    if (!match) return [text.trim(), parts.reverse()];
    parts.push(match[1]); text = text.slice(0, match.index);
  }
}
const escapeRE = text => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
export function sortKey(title, series = SERIES) {
  const key = title.toLowerCase().replace(/^the\s+/, '');
  for (let name of series) {
    name = asciiText(name).trim().toLowerCase();
    if (name && new RegExp(`(?<!\\w)${escapeRE(name)}(?!\\w)`).test(key)) return `${name} ${key}`;
  }
  return key;
}
export function setTitles(games, cores, series = SERIES) {
  const groups = new Map();
  for (const game of games) {
    const [base, parts] = titleParts(asciiText(stem(game.relative)));
    const key = JSON.stringify([cores[game.core].tag, base.slice(0, 63).toLowerCase()]);
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push({ game, base, parts });
  }
  for (const group of groups.values()) {
    let differing = -1;
    if (group.length > 1) for (let i = 0; i < Math.max(...group.map(g => g.parts.length)); i++) {
      if (new Set(group.map(g => g.parts[i] ?? '')).size > 1) { differing = i; break; }
    }
    for (const { game, base, parts } of group) {
      const suffix = differing >= 0 && differing < parts.length ? ` ${parts[differing]}` : '';
      game.title = base.slice(0, Math.max(0, 63 - suffix.length)) + suffix.slice(0, 63);
      game.key = sortKey(game.title, series);
    }
  }
  games.sort((a, b) => Number(/^[a-z]/.test(a.key)) - Number(/^[a-z]/.test(b.key)) || compare(a.key, b.key)
    || compare(cores[a.core].id, cores[b.core].id) || compare(cores[a.core].tag, cores[b.core].tag) || compare(a.relative, b.relative));
}
export const artName = text => text.replace(/[&*/:`<>?\\|\"]/g, '_');
export const artKey = text => asciiText(text).toLowerCase().split(' # ')[0]
  .replace(/\b(the|a|disney's)\b/g, ' ').replace(/\b(classic nes|famicom mini)( series)?\b/g, 'classic')
  .replaceAll('&', '_').replace(/[^a-z0-9]+/g, '');
export function findArt(paths, name) {
  const wanted = artName(name), images = paths.filter(p => extension(p) === 'png').sort(compare);
  return images.find(p => basename(p) === `${wanted}.png`) ?? images.find(p => stem(p).toLowerCase() === wanted.toLowerCase())
    ?? images.find(p => titleParts(stem(p))[0].toLowerCase() === titleParts(wanted)[0].toLowerCase());
}
