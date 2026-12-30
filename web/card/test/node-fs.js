import * as fs from 'node:fs/promises';
import { resolve, dirname, sep } from 'node:path';
export class NodeFS {
  constructor(root) {this.root=resolve(root);}
  path(path) {
    const absolute=resolve(this.root,path);
    if(absolute!==this.root&&!absolute.startsWith(this.root+sep)) throw new Error('Path outside test card');
    return absolute;
  }
  async list(path) {return (await fs.readdir(this.path(path),{withFileTypes:true})).map(e=>({name:e.name,kind:e.isSymbolicLink()?'symlink':e.isDirectory()?'directory':e.isFile()?'file':'other'}));}
  async read(path) {return new Uint8Array(await fs.readFile(this.path(path)));}
  async write(path,bytes) {const p=this.path(path);await fs.mkdir(dirname(p),{recursive:true});await fs.writeFile(p,bytes);}
  async remove(path) {try{await fs.unlink(this.path(path));}catch(e){if(e.code!=='ENOENT')throw e;}}
}
