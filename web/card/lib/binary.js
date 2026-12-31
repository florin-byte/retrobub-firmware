import { asciiText, NO_THUMB } from './rules.js';
const enc = new TextEncoder(), dec = new TextDecoder();
export const view = bytes => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
export function fixed(out, at, size, string) { out.set(enc.encode(string).subarray(0,size),at); }
export function letters(keys) { return Array.from({length:26}, (_,i) => {
  const first = String.fromCharCode(97+i), n = keys.findIndex(k => k.slice(0,1) >= first && k.slice(0,1) <= 'z');
  return n < 0 ? keys.length : n;
}); }
// The most games in one list; the same number is in scripts/rev2/make_games_index.py.
export const MAX_GAMES = 8192;
export function makeIndex(games, cores) {
  if (games.length > MAX_GAMES) throw new Error(`This card has ${games.length.toLocaleString('en-US')} games and the list holds at most ${MAX_GAMES.toLocaleString('en-US')}. Nothing was changed on the card. Take some games off and try again.`);
  const paths = games.map(g => enc.encode(g.relative.normalize('NFC')));
  const lists = cores.map(c => games.flatMap((g,i) => cores[g.core].id === c.id ? [i] : []));
  const pool = paths.reduce((n,p) => n+p.length,0), pathAt = 136 + cores.length*40 + games.length*80;
  const consoleAt = pathAt + pool, consoleSize = cores.length*112 + lists.reduce((n,l) => n+l.length*4,0);
  const out = new Uint8Array(consoleAt + consoleSize), d = view(out), u16=(a,v)=>d.setUint16(a,v,true), u32=(a,v)=>d.setUint32(a,v,true);
  fixed(out,0,4,'RBG1'); u16(4,136); u16(6,40); u16(8,80); u16(10,cores.length);
  u32(12,games.length); u32(16,pathAt); u32(20,pool);
  letters(games.map(g=>g.key)).forEach((v,i)=>u32(24+i*4,v)); u32(128,consoleAt); u32(132,consoleSize);
  cores.forEach((c,i) => { fixed(out,136+i*40,32,c.id); fixed(out,168+i*40,8,asciiText(c.tag)); });
  let offset = 0;
  games.forEach((g,i) => {
    const at = 136+cores.length*40+i*80;
    fixed(out,at,64,g.title); u32(at+64,offset); u16(at+68,paths[i].length); out[at+70]=g.core; out[at+71]=g.genres ?? 0; u32(at+72,g.thumb ?? NO_THUMB); out[at+76]=g.arcade ?? 0;
    out.set(paths[i],pathAt+offset); offset += paths[i].length;
  });
  let listOffset=cores.length*112;
  lists.forEach((list,i) => {
    const at=consoleAt+i*112; u32(at,list.length); u32(at+4,listOffset);
    letters(list.map(j=>games[j].key)).forEach((v,j)=>u32(at+8+j*4,v));
    list.forEach(j=>{u32(consoleAt+listOffset,j); listOffset+=4;});
  });
  return out;
}
export function makeThumbs(pictures, size=80) {
  const out=new Uint8Array(16+pictures.length*size*size*2), d=view(out);
  fixed(out,0,4,'RBT1'); d.setUint16(4,size,true); d.setUint16(6,size,true); d.setUint32(8,pictures.length,true);
  pictures.forEach((p,i)=>{ if(p.length!==size*size*2) throw new Error('Invalid thumbnail size'); out.set(p,16+i*p.length); });
  return out;
}
export function oldCovers(index, thumbs) {
  const result=new Map();
  if (!index || !thumbs) return result;
  try {
    const d=view(index), t=view(thumbs), magic=(b)=>dec.decode(b.subarray(0,4));
    if (magic(index)!=='RBG1'||magic(thumbs)!=='RBT1'||t.getUint16(4,true)!==80||t.getUint16(6,true)!==80) throw Error();
    const h=d.getUint16(4,true), c=d.getUint16(6,true), r=d.getUint16(8,true), nc=d.getUint16(10,true), ng=d.getUint32(12,true);
    const pa=d.getUint32(16,true), pl=d.getUint32(20,true), count=t.getUint32(8,true), bytes=12800;
    if(h<128||h>4096||c<40||c>256||r<80||r>256||nc>64||ng>100000||h+nc*c+ng*r>pa||pa+pl>index.length||16+count*bytes>thumbs.length) throw Error();
    for(let i=0;i<ng;i++) {
      const at=h+nc*c+i*r, offset=d.getUint32(at+64,true), length=d.getUint16(at+68,true), thumb=d.getUint32(at+72,true);
      if(length>255||offset+length>pl) throw Error();
      if(thumb<count) result.set(dec.decode(index.subarray(pa+offset,pa+offset+length)),thumbs.slice(16+thumb*bytes,16+(thumb+1)*bytes));
    }
    return result;
  } catch { throw new Error('The previous game list or covers are damaged; old covers cannot be kept.'); }
}
