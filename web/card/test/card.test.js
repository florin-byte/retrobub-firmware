import test from 'node:test';
import { readFileSync } from 'node:fs';
import { readGenres } from '../lib/genres.js';
import assert from 'node:assert/strict';
import { mkdtemp, mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { NodeFS } from './node-fs.js';
import { PYTHON, pillowDecoder } from './decode.js';
import { asciiText, titleParts, sortKey, artName, artKey, findArt, setTitles, NO_THUMB, stem } from '../lib/rules.js';
import { scanCard as scanWithGenres } from '../lib/scan.js';
import { artChoices, Downloader } from '../lib/art.js';
import { makeIndex, MAX_GAMES, makeThumbs, oldCovers, view } from '../lib/binary.js';
import { thumbnail, consolePicture } from '../lib/images.js';
import { prepareCard as prepareWithGenres, writePrepared, readArt } from '../lib/prepare.js';
import { BrowserFS } from '../lib/browser-fs.js';
const testGenreBytes = new Uint8Array(readFileSync(new URL('../lib/genres.rbn', import.meta.url)));
const testGenres = readGenres(testGenreBytes);

// Tests use the shipped table locally; cover fetch mocks remain specific to covers.
const prepareCard = (card, options = {}) => prepareWithGenres(card, { genres: testGenres, ...options });
const scanCard = (card, options = {}) => scanWithGenres(card, { genres: testGenres, ...options });

const enc=new TextEncoder();
const token=n=>new Uint8Array([137,80,78,71,n]);
const rgba=(w,h,color)=>({width:w,height:h,data:Uint8Array.from(Array.from({length:w*h},()=>color).flat())});
const fakeDecode=async bytes=>rgba(2,4,[bytes.at(-1),0,0,255]);
const missing=()=>Object.assign(new Error('missing'),{code:'ENOENT'});
class MemoryFS {
  constructor(files={}) {this.files=new Map(Object.entries(files).map(([k,v])=>[k,typeof v==='string'?enc.encode(v):v]));this.writes=[];}
  async list(path) {
    const entries=new Map(), prefix=path?path+'/':'';
    for(const file of this.files.keys()) if(file.startsWith(prefix)) {
      const rest=file.slice(prefix.length),parts=rest.split('/');entries.set(parts[0],{name:parts[0],kind:parts.length>1?'directory':'file'});
    }
    if(path&&!entries.size) throw missing();return [...entries.values()];
  }
  async read(path) {if(!this.files.has(path))throw missing();return this.files.get(path);}
  async write(path,bytes) {this.writes.push(['write',path]);this.files.set(path,bytes);}
  async remove(path) {this.writes.push(['remove',path]);this.files.delete(path);}
}
function oracle(mode,path) {
  const r=spawnSync(PYTHON,[fileURLToPath(new URL('./reference.py',import.meta.url)),mode,...(path?[path]:[])],
    {encoding:'utf8',env:{...process.env,PYTHONDONTWRITEBYTECODE:'1'},maxBuffer:100*1024*1024});
  assert.equal(r.status,0,r.stderr);return JSON.parse(r.stdout);
}
async function core(fs,id,extensions) {
  await fs.write(`cores/${id}/core.json`,enc.encode(JSON.stringify({metadata:{id,name:id+' console'}})));
  await fs.write(`cores/${id}/files.json`,enc.encode(JSON.stringify({files:[{id:0,user_selected:true,extensions},
    {id:1,user_selected:true,extensions:['bios']},{id:0,user_selected:false,extensions:['ignored']}]})));
}

test('title, suffix, ASCII, series and art rules from Python cases',()=>{
  assert.equal(asciiText('Pokémon 雪'),'Pokemon ?');
  assert.deepEqual(titleParts('Zelda (USA) (Rev 1) [!]'),['Zelda',['(USA)','(Rev 1)','[!]']]);
  assert.equal(sortKey('The Adventure'),'adventure');assert.equal(sortKey('Sonicade',['Sonic']),'sonicade');
  assert.equal(sortKey('Dr. Mario'),'mario dr. mario');
  assert.equal(artName('&*/:`<>?\\|"'),'_'.repeat(11));
  assert.equal(artKey("Disney's The Game & A # alternate"),'game');
  assert.equal(findArt(['Game (USA).png','Game (Europe).png'],'Game (Japan)'),'Game (Europe).png');
  assert.equal(findArt(['Mixed.PNG'],'mIxEd'),'Mixed.PNG');
  assert.equal(findArt(['A_B_.png'],'A&B?'),'A_B_.png');
  const cores=[{id:'GB',tag:'GB'}],games=['Super Mario.gb','Dr. Mario.gb','The Alpha.gb','Pokémon 雪.gb','X'.repeat(80)+'.gb'].map(relative=>({relative,core:0}));
  setTitles(games,cores,['Alpha']);assert.deepEqual(games.map(g=>g.title),['The Alpha','Dr. Mario','Pokemon ?','Super Mario','X'.repeat(63)]);
});

test('fixture index, letters, console lists, NFC paths and cue selection equal the Python writer',async()=>{
  const tmp=fileURLToPath(new URL('./tmp/',import.meta.url));await mkdir(tmp,{recursive:true});
  const root=await mkdtemp(tmp+'node-'),fs=new NodeFS(root);
  await core(fs,'Retro-Bub.MD',['bin','md','sav','txt']);await core(fs,'Retro-Bub.Saturn',['cue','bin','iso']);await core(fs,'Example.Unknown',['xyz']);
  const names=['roms/gb/2 Fast.gb','roms/gb/Alpha.gb','roms/gb/The Adventure.gb','roms/gb/Dr. Mario (USA).gb',
    'roms/gb/Super Mario Land (Europe).gb','roms/gba/Dr. Mario (USA).gba','roms/gb/Zelda (USA) (Rev 1) [!].gb',
    'roms/gb/Zelda (USA) (Rev 2) [!].gb','roms/gb/Pokémon.gb','roms/gbc/Color.GBC','roms/megadrive/Drive.bin',
    'roms/disc/Disc.cue','roms/disc/Unused.iso','Other.xyz'];
  for(const name of names)await fs.write(name,enc.encode(name.endsWith('.cue')?'FILE "Track.bin" BINARY\n':''));
  for(const name of ['roms/disc/Track.bin','Unplaced.bin','save.sav','notes.txt','boot.bios','no.ignored','.hidden.gb','._Apple.gb',
    '.hidden/Hidden.gb','cores/Hidden.gb','games/Hidden.gb','settings/Hidden.gb','cheats/Hidden.gb','SYSTEM-data/Hidden.gb'])await fs.write(name,new Uint8Array());
  await fs.write('roms/gb/Poke\u0301mon extra.gb',new Uint8Array());
  await fs.write('roms/saturn/a/Game.cue',enc.encode('REM nothing named here\n'));
  await fs.write('roms/saturn/a/Game.iso',new Uint8Array());
  await fs.write('roms/saturn/b/Two.cue',enc.encode('file Two.BIN binary\n  FILE "sub\\Two (Track 2).bin" BINARY\n'));
  for(const name of ['two.bin','Two (Track 2).bin','Other.iso'])await fs.write(`roms/saturn/b/${name}`,new Uint8Array());
  await fs.write('cores/Example.Empty/core.json',enc.encode(JSON.stringify({metadata:{id:'Example.Empty',name:'Empty'}})));
  await fs.write('roms/gb/'+'Y'.repeat(240)+'.gb',new Uint8Array());
  const scan=await scanCard(fs),ref=oracle('index',root),index=makeIndex(scan.games,scan.cores);
  assert.equal(Buffer.from(index).toString('hex'),ref.index);
  assert.deepEqual(scan.skipped.map(({ path, message }) => [path, message]), ref.skipped);
  assert.deepEqual(scan.games.map(game => game.relative), ref.paths);
  assert(scan.games.some(g=>g.relative.includes('e\u0301')));
});

test('art_choices agrees with Python on every game and real cover list',()=>{
  const {cases,listings}=oracle('choices');assert(cases.length>=1294);
  for(const [system,name,expected]of cases)assert.deepEqual(artChoices(name,listings[system]??[]),expected,`${system}: ${name}`);
});

test('80x80 ARGB1555 thumbnail geometry, alpha threshold and deduplication',async()=>{
  const image={width:2,height:1,data:Uint8Array.from([255,255,255,127,0,255,0,128])};
  assert.deepEqual([...new Uint16Array(thumbnail(image,2).buffer)],[0,0x83e0,0,0]);
  assert.deepEqual([...new Uint16Array(thumbnail(rgba(8,4,[0,0,255,255]),4).buffer)],[...Array(4).fill(0),...Array(8).fill(0x801f),...Array(4).fill(0)]);
  const card=new MemoryFS({'A.gb':'','B.gba':'','A.png':token(255),'B.png':token(255)});
  const p=await prepareCard(card,{decode:fakeDecode,download:false});
  assert.equal(p.summary.own,2);assert.equal(view(p.thumbs).getUint32(8,true),1);assert.equal(p.thumbs.length,16+12800);
  assert.equal(p.games[0].thumb,p.games[1].thumb);assert.equal(new TextDecoder().decode(p.thumbs.slice(0,4)),'RBT1');
  assert.equal(view(p.thumbs).getUint16(4,true),80);assert.equal(view(p.thumbs).getUint32(12,true),0);
});

test('RBI crop, corner background fill, sizes, empty picture and alpha',()=>{
  const image=rgba(400,300,[255,255,255,255]);
  for(let y=100;y<200;y++)for(let x=100;x<300;x++)image.data.set([200,0,0,255],(y*400+x)*4);
  const out=consolePicture(image,96,64),d=view(out);
  assert.equal(new TextDecoder().decode(out.slice(0,4)),'RBI1');assert.equal(d.getUint16(4,true),96);assert.equal(d.getUint16(6,true),48);
  assert.equal(out.length,8+96*48*2);assert.equal(d.getUint16(8+(24*96+48)*2,true),0xe400);
  assert.equal(view(consolePicture(image,192,128)).getUint16(4,true),192);
  assert.throws(()=>consolePicture(image,0,0),/Choose a board/);
  assert.throws(()=>consolePicture(rgba(2,2,[0,0,0,0]),96,64),/empty/);
  assert.throws(()=>consolePicture(rgba(2,2,[255,255,255,255]),96,64),/empty/);
  const transparent=rgba(8,8,[0,0,0,0]);transparent.data.set([0,0,200,255],(3*8+3)*4);
  const blue=consolePicture(transparent,96,64);assert.equal(view(blue).getUint16(4,true),1);assert.equal(view(blue).getUint16(8,true),0x8019);
});

test('cover priority: card beside, Imgs, never MUOS, computer exact then find_art, previous, download',async()=>{
  const base={'A.gb':'','A.png':token(1),'iMgS/A.jpg':token(2),'MUOS/info/catalogue/GB/box/A.webp':token(3)};
  const external=new MemoryFS({'nested/A.jpg':token(4),'fallback/A (USA).png':token(5)}),card=new MemoryFS(base);
  let downloads=0;
  const fetch = async url => {
    downloads++;
    return url.includes('api.github')
      ? { ok: true, json: async () => ({ tree: [{ path: 'Named_Boxarts/A.png' }] }) }
      : { ok: true, arrayBuffer: async () => token(6).buffer };
  };
  const first=await prepareCard(card,{external,decode:fakeDecode,fetch});assert.equal(first.summary.own,1);assert.equal(downloads,0);
  const pixel=p=>view(p.thumbs).getUint16(16+(38*80+39)*2,true);
  // Use different 5-bit red values to make the winning source observable.
  const decode=async b=>rgba(2,4,[b.at(-1)*32,0,0,255]);
  for(const [deletePath,expected]of [[null,1],['A.png',2],['iMgS/A.jpg',4]]) {
    if(deletePath)card.files.delete(deletePath);
    const p=await prepareCard(card,{external,decode,fetch});assert.equal(pixel(p),0x8000|(expected*4<<10));
  }
  external.files.delete('nested/A.jpg');const fallback=await prepareCard(card,{external,decode,fetch});assert.equal(pixel(fallback),0x8000|(20<<10));
  await writePrepared(card,fallback);external.files.clear();
  const kept=await prepareCard(card,{external,decode,fetch});assert.equal(kept.summary.kept,1);assert.equal(downloads,0);
  const downloaded=await prepareCard(card,{external,decode,fetch,redownload:true});assert.equal(downloaded.summary.downloaded,1);assert.equal(downloads,2);
});

test('old covers follow NFC game paths across reordered records and changed titles',async()=>{
  const card=new MemoryFS({'Zelda (USA).gb':'','Zelda (USA).png':token(255)});
  const first=await prepareCard(card,{decode:fakeDecode,download:false});await writePrepared(card,first);
  card.files.delete('Zelda (USA).png');card.files.set('Alpha.gb',new Uint8Array());card.files.set('Zelda (Europe).gb',new Uint8Array());
  const second=await prepareCard(card,{decode:fakeDecode,download:false});
  assert.equal(second.summary.kept,1);assert(second.games.find(g=>g.relative==='Zelda (USA).gb').title.includes('(USA)'));
  assert.equal(second.games.find(g=>g.relative==='Zelda (USA).gb').thumb,0);
  assert.equal(second.games.find(g=>g.relative==='Alpha.gb').thumb,NO_THUMB);
  assert.equal(oldCovers(second.index,second.thumbs).size,1);
  assert.throws(()=>oldCovers(new Uint8Array(4),new Uint8Array(4)),/damaged/);
});

test('local libretro links follow the sibling PNG and stop at two reads',async()=>{
  const fs=new MemoryFS({'Named_Boxarts/A.png':'B.png','Named_Boxarts/B.png':token(240)});
  assert.deepEqual(await readArt(fs,'Named_Boxarts/A.png'),token(240));
  fs.files.set('Named_Boxarts/B.png',enc.encode('A.png'));assert.deepEqual(await readArt(fs,'Named_Boxarts/A.png'),enc.encode('A.png'));
});

test('download listing cache, shared in-flight request, truncation, expiry, link and HTTP limit', async () => {
  const cacheData = new Map();
  const cache = { get: key => cacheData.get(key), set: (key, value) => cacheData.set(key, value) };
  const warnings = [];
  const calls = [];
  let truncated = true;
  const fetch = async url => {
    calls.push(url);
    if (url.includes('api.github')) {
      return { ok: true, json: async () => ({ truncated,
        tree: [{ path: 'Named_Boxarts/A (USA).png' }, { path: 'Named_Snaps/B.png' }],
      }) };
    }
    return { ok: true, arrayBuffer: async () => url.endsWith('A.png')
      ? enc.encode('A (USA).png').buffer : token(200).buffer };
  };
  const options = { cache, fetch, warn: warning => warnings.push(warning) };
  const downloader = new Downloader(options);
  const lists = await Promise.all([
    downloader.listing('Nintendo - Game Boy'), downloader.listing('Nintendo - Game Boy'),
  ]);
  assert.deepEqual(lists, [['A (USA)'], ['A (USA)']]);
  assert.equal(calls.length, 1);
  assert.match(warnings[0], /incomplete/);
  assert.equal(cacheData.size, 0);
  truncated = false;
  await new Downloader(options).listing('Nintendo - Game Boy');
  assert.equal(calls.length, 2);
  await new Downloader(options).listing('Nintendo - Game Boy');
  assert.equal(calls.length, 2);
  cacheData.get('Nintendo - Game Boy').time -= 86400001;
  await new Downloader(options).listing('Nintendo - Game Boy');
  assert.equal(calls.length, 3);
  assert.deepEqual(await downloader.fetchArt('Nintendo - Game Boy', 'A'), token(200));
  assert.equal(calls.length, 5);
  const limited = new Downloader({
    warn: warning => warnings.push(warning),
    fetch: async () => ({ ok: false, status: 403, headers: new Headers({ 'x-ratelimit-remaining': '0' }) }),
  });
  assert.deepEqual(await limited.listing('x'), []);
  assert(limited.limited);
  assert(warnings.some(warning => warning.includes('download limit')));
});

test('download tries at most four releases, supports failure and limits concurrency to three',async()=>{
  const card=new MemoryFS(Object.fromEntries(['A.gb','A (USA).gb','A (Europe).gb','A (Japan).gb','A (World).gb'].map(n=>[n,''])));
  let active=0,peak=0,images=0,listCalls=0;
  const fetch=async url=>{
    if(url.includes('api.github')){listCalls++;return {ok:true,json:async()=>({tree:['USA','World','Europe','Japan','Korea'].map(r=>({path:`Named_Boxarts/A (${r}) (Rev 1).png`}))})};}
    active++;peak=Math.max(peak,active);images++;await new Promise(r=>setTimeout(r,1));active--;
    return {ok:true,arrayBuffer:async()=>token(1).buffer};
  };
  const result=await prepareCard(card,{fetch,decode:async()=>{throw new Error('bad picture');}});
  assert.equal(images,20);assert.equal(listCalls,1);assert(peak<=3);assert.equal(result.summary.missing,5);assert.equal(result.games.length,5);
  const limited=await prepareCard(card,{fetch:async()=>({ok:false,status:429,headers:new Headers()}),decode:fakeDecode});
  assert.equal(limited.summary.missing, 5);
  assert(limited.warnings.some(note => note.message.includes('limit')));
});

test('cancelled preparation and cancelled final call perform no writes',async()=>{
  const card=new MemoryFS({'A.gb':'','A.png':token(200),'games/recent.txt':'keep','games/favorites.txt':'keep too'}),controller=new AbortController();
  await assert.rejects(prepareCard(card,{decode:async bytes=>{controller.abort();return fakeDecode(bytes);},signal:controller.signal,download:false}),{name:'AbortError'});
  assert.deepEqual(card.writes,[]);
  const p=await prepareCard(card,{decode:fakeDecode,download:false});
  await assert.rejects(writePrepared(card,p,{signal:controller.signal}),{name:'AbortError'});assert.deepEqual(card.writes,[]);
});

test('write order, icon removal, unchanged favorites and explicit interruption error', async () => {
  const card = new MemoryFS({
    'A.gb': '', 'games/recent.txt': 'keep', 'games/favorites.txt': 'keep too',
    'games/consoles/Game-Bub.GBA.rbi': 'old',
  });
  const icons = new Map([['Game-Bub.GBA', null], ['Game-Bub.GB', token(160)]]);
  // A picture of one flat color is all background; this one has a transparent corner.
  const iconDecode = async bytes => {
    const image = await fakeDecode(bytes);
    image.data[3] = 0;
    return image;
  };
  await assert.rejects(prepareCard(card, { decode: iconDecode, download: false, icons }), /Choose a board/);
  assert.deepEqual(card.writes, []);
  const prepared = await prepareCard(card, { decode: iconDecode, download: false, icons, board: [96, 64] });
  await writePrepared(card, prepared);
  assert.deepEqual(card.writes.map(operation => operation[1]), [
    'games/index.rbg', 'games/thumbs.rbt', 'games/consoles/Game-Bub.GBA.rbi',
    'games/consoles/Game-Bub.GB.rbi', 'games/index-report.txt', 'games/folders.txt', 'games/index.rbg', 'games/index.rbg.old',
  ]);
  assert.equal(new TextDecoder().decode(await card.read('games/recent.txt')), 'keep');
  assert.equal(new TextDecoder().decode(await card.read('games/favorites.txt')), 'keep too');
  const saved = card.write.bind(card);
  card.write = async (path, data) => {
    if (path === 'games/thumbs.rbt') {
      assert(!card.files.has('games/index.rbg'));
      throw new Error('removed');
    }
    await saved(path, data);
  };
  await assert.rejects(writePrepared(card, prepared), /No game list on the card/);
  assert(!card.files.has('games/index.rbg'));
});

test('browser adapter closes writes, ignores missing removal and preserves write failures',async()=>{
  const seen=[];const handle={getFileHandle:async()=>({createWritable:async()=>({write:async data=>seen.push(data),close:async()=>seen.push('close'),abort:async()=>seen.push('abort')}),getFile:async()=>({arrayBuffer:async()=>token(1).buffer})}),
    removeEntry:async()=>{throw Object.assign(new Error('missing'),{name:'NotFoundError'});}};
  const fs=new BrowserFS(handle);await fs.write('file',token(2));assert.equal(seen.at(-1),'close');assert.deepEqual(await fs.read('file'),token(1));await fs.remove('missing');
  handle.getFileHandle=async()=>({createWritable:async()=>({write:async()=>{throw new Error('full');},abort:async()=>seen.push('abort')})});
  await assert.rejects(fs.write('file',token(2)),/full/);assert.equal(seen.at(-1),'abort');
});

test('real PNG bytes decode through the test adapter before shared image processing',async()=>{
  const decoder=pillowDecoder();
  try {
    const r=spawnSync(PYTHON,['-c','from PIL import Image; import io,sys; b=io.BytesIO(); Image.new("RGBA",(2,4),(255,0,0,255)).save(b,format="PNG");sys.stdout.buffer.write(b.getvalue())']);
    assert.equal(r.status,0);const image=await decoder.decode(new Uint8Array(r.stdout));assert.equal(image.width,2);
    const thumb=thumbnail(image,4);assert.deepEqual([...new Uint16Array(thumb.buffer)],[0,0xfc00,0xfc00,0,0,0xfc00,0xfc00,0,0,0xfc00,0xfc00,0,0,0xfc00,0xfc00,0]);
  }finally{decoder.close();}
});

test('every console gets a picture: the PNG on the card, else the standard one; covers also for new cores', async () => {
  const core = (id, name, extension) => ({
    [`cores/${id}/core.json`]: JSON.stringify({ metadata: { id, name } }),
    [`cores/${id}/files.json`]: JSON.stringify({ files: [{ id: 0, user_selected: true, extensions: [extension] }] }),
  });
  const card = new MemoryFS({
    ...core('alanswx.ColecoVision', 'ColecoVision', 'col'), ...core('elipsitz.N64', 'Nintendo 64', 'z64'),
    ...core('Someone.Odd', 'Odd machine', 'odd'), ...core('Retro-Bub.MD', 'Mega Drive', 'md'),
    ...core('Has.Own', 'PC Engine', 'pce'), 'cores/Has.Own/icon.rbi': 'the core brings it',
    'Zaxxon.col': '', 'Mario.z64': '', 'Thing.odd': '', 'Sonic.md': '',
    'games/consoles/n64.PNG': token(9),
  });
  const asked = [];
  const fetch = async url => {
    asked.push(decodeURIComponent(url));
    if (url.includes('/git/trees/')) return { ok: true, json: async () => ({ tree: [] }), headers: new Headers() };
    return { ok: true, arrayBuffer: async () => new Uint8Array([...token(7), ...new Uint8Array(500)]).buffer };
  };
  // The standard pictures are real PNG files next to the page; the fake decoder takes their last byte.
  const decode = async bytes => { const image = await fakeDecode(bytes); image.data[3] = 0; return image; };
  const without = await prepareCard(card, { fetch, decode });
  assert.equal(without.consoles.size, 0);
  assert(without.warnings.some(note => note.kind === 'console-board'));
  asked.length = 0;
  const prepared = await prepareCard(card, { fetch, decode, board: [96, 64], download: false });
  // Standard for the consoles that have one, the card's PNG for N64; nothing for a machine nobody
  // knows or for a core that brings its picture. Standard pictures need no download.
  assert.deepEqual([...prepared.consoles.keys()].sort(),
    ['Game-Bub.GB', 'Game-Bub.GBA', 'Retro-Bub.MD', 'alanswx.ColecoVision', 'elipsitz.N64']);
  assert.deepEqual([prepared.summary.consolesOwn, prepared.summary.consolesStandard], [1, 4]);
  assert.deepEqual(asked, []);
  assert.match(new TextDecoder().decode(prepared.report), /Console pictures: 1 of your own, 4 standard/);
  await prepareCard(card, { fetch, decode, board: [96, 64] });
  for (const system of ['Coleco_-_ColecoVision', 'Nintendo_-_Nintendo_64', 'Sega_-_Mega_Drive_-_Genesis']) {
    assert(asked.some(url => url.includes(`libretro-thumbnails/${system}/`)), system);
  }
  // A picture that is on the card is kept.
  await writePrepared(card, prepared);
  assert.equal((await prepareCard(card, { fetch, decode, board: [96, 64] })).consoles.size, 0);
  // The card moves to the other board: the standard pictures are made again in its size, the
  // user's own is not touched.
  const moved = await prepareCard(card, { fetch, decode, board: [192, 128], download: false });
  assert.deepEqual([...moved.consoles.keys()].sort(),
    ['Game-Bub.GB', 'Game-Bub.GBA', 'Retro-Bub.MD', 'alanswx.ColecoVision']);
  // The standard picture cannot be read: the user's own stays, and the rest is still prepared.
  const offline = await prepareCard(card, { fetch, decode: async bytes => {
    if (bytes.length > 100) throw new Error('unreadable'); return decode(bytes); },
    board: [96, 64], download: false, icons: new Map([['elipsitz.N64', null]]) });
  assert.equal(offline.consoles.has('elipsitz.N64'), false);
  // Removing the user's own picture puts the standard one in its place; without one it is removed.
  const standard = await card.read('games/consoles/alanswx.ColecoVision.rbi');
  await card.write('games/consoles/Someone.Odd.rbi', token(1));
  const removed = await prepareCard(card, { fetch, decode, board: [96, 64], download: false,
    icons: new Map([['elipsitz.N64', null], ['Someone.Odd', null], ['alanswx.ColecoVision', token(3)]]) });
  assert.equal(removed.consoles.get('Someone.Odd'), null);
  assert.notDeepEqual(removed.consoles.get('alanswx.ColecoVision'), standard);
  assert.equal(removed.consoles.get('elipsitz.N64').length > 8, true);
  assert.deepEqual([removed.summary.consolesOwn, removed.summary.consolesStandard], [1, 1]);
});

test('a folder named after a new core decides an extension that two cores take', async () => {
  const core = (id, extensions) => ({
    [`cores/${id}/core.json`]: JSON.stringify({ metadata: { id, name: id } }),
    [`cores/${id}/files.json`]: JSON.stringify({ files: [{ id: 0, user_selected: true, extensions }] }),
  });
  const card = new MemoryFS({
    ...core('Wenwald.2600', ['a26', 'bin']), ...core('Retro-Bub.MD', ['md', 'bin']),
    'roms/2600/Pitfall.bin': '', 'roms/megadrive/Sonic.bin': '', 'roms/Atari/Unknown.bin': '',
  });
  const scan = await scanCard(card);
  assert.deepEqual(scan.games.map(game => `${scan.cores[game.core].id} ${game.relative}`).sort(),
    ['Retro-Bub.MD roms/megadrive/Sonic.bin', 'Wenwald.2600 roms/2600/Pitfall.bin']);
  assert(scan.skipped.some(entry => entry.kind === 'ambiguous' && entry.path === 'roms/Atari/Unknown.bin'));
});

test('a card with too many games is refused before anything is written', () => {
  const cores = [{ id: 'Game-Bub.GBA', tag: 'GBA' }];
  const games = Array.from({ length: MAX_GAMES }, () => ({ title: 'G', key: 'g', relative: 'roms/gba/g.gba', core: 0, thumb: 0 }));
  assert.equal(view(makeIndex(games, cores)).getUint32(12, true), 8192);
  assert.throws(() => makeIndex([...games, games[0]], cores), /8,193 games/);
});
