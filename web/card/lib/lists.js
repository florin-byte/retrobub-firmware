import { compare } from './rules.js';
import { optionalList, text } from './scan.js';

const lower = value => value.replace(/[A-Z]/g, c => c.toLowerCase());
const normalize = value => lower(value.replaceAll('\\', '/').replace(/^[A-Za-z]:/, '').replace(/^\/+/, ''));
// The Games screen keeps ASCII letters and digits, collapsing separators to a space.
const searchFold = value => value.replace(/[a-z]/g, c => c.toUpperCase())
  .replace(/[^A-Z0-9]+/g, ' ').replace(/^ /, '');

export function missingLines(content, games) {
  const paths = new Set(games.map(game => normalize(game.relative)));
  const names = new Map();
  for (const path of paths) {
    const name = path.split('/').at(-1);
    names.set(name, (names.get(name) ?? 0) + 1);
  }
  const missing = [];
  let used = 0;
  for (let line of content.replace(/^\ufeff/, '').split(/\r?\n/)) {
    line = line.trim();
    if (!line || line.startsWith('#')) continue;
    if (++used > 500) break;
    const original = line;
    line = line.replace(/^\d+\t/, '').trim();
    let found = false;
    if (new TextEncoder().encode(original).length <= 512) {
      if (/^search:/i.test(line)) {
        const query = searchFold(line.slice(7).trim());
        found = games.some(game => searchFold(game.title).includes(query));
      } else {
        const path = normalize(line);
        if (path.endsWith('/')) found = [...paths].some(game => game.startsWith(path));
        else found = paths.has(path) || names.get(path.split('/').at(-1)) === 1;
      }
    }
    if (!found) missing.push(original);
  }
  return missing;
}

export async function listNotices(card, games) {
  const files = (await optionalList(card, 'games/lists'))
    .filter(entry => entry.kind === 'file' && !entry.name.startsWith('.') && /\.txt$/i.test(entry.name))
    .filter(entry => {
      const name = entry.name.slice(0, -4);
      return Array.from(name).length <= 24 && !/[/\\:*?"<>|]/.test(name);
    })
    .sort((a, b) => Number(lower(b.name) === 'favorites.txt') - Number(lower(a.name) === 'favorites.txt')
      || compare(a.name, b.name)).slice(0, 24);
  const notices = [];
  for (const file of files) {
    const path = `games/lists/${file.name}`;
    for (const line of missingLines(text(await card.read(path)), games)) {
      notices.push({ kind: 'list-unmatched', path, message: `No game found: ${line}` });
    }
  }
  return notices;
}
