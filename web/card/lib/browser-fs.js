// Adapter contract: list(path) -> [{name,kind}], read -> Uint8Array, write, remove.
// Paths are relative, slash separated. Missing files use NotFoundError (ENOENT in Node).
export class BrowserFS {
  constructor(handle) {this.handle=handle;this.listings=new Map();}
  async directory(path,create=false) {
    let handle=this.handle;
    for(const part of path.split('/').filter(Boolean)) {
      if(part==='.'||part==='..') throw new Error('Invalid card path');
      handle=await handle.getDirectoryHandle(part,{create});
    }
    return handle;
  }
  async parent(path,create=false) {
    const parts=path.split('/'),name=parts.pop();
    if(!name||name==='.'||name==='..') throw new Error('Invalid card path');
    return [await this.directory(parts.join('/'),create),name];
  }
  async list(path, { refresh = false } = {}) {
    if (refresh) this.listings.delete(path);
    if (!this.listings.has(path)) {
      this.listings.set(path, (async () => {
        const entries = [];
        for await (const [name, handle] of (await this.directory(path)).entries()) {
          entries.push({ name, kind: handle.kind });
        }
        return entries;
      })());
    }
    return this.listings.get(path);
  }
  async read(path) {
    const [parent,name]=await this.parent(path),file=await (await parent.getFileHandle(name)).getFile();
    return new Uint8Array(await file.arrayBuffer());
  }
  async write(path,bytes) {
    const [parent,name]=await this.parent(path,true),handle=await parent.getFileHandle(name,{create:true}),writer=await handle.createWritable();
    try {await writer.write(bytes);await writer.close();}catch(error){try{await writer.abort();}catch{} throw error;}
    this.listings.clear();
  }
  async remove(path) {
    try {const [parent,name]=await this.parent(path);await parent.removeEntry(name);}catch(error){if(error.name!=='NotFoundError')throw error;}
    this.listings.clear();
  }
}
export async function decodeImage(bytes) {
  let image;
  let canvas;
  try {
    image = await createImageBitmap(new Blob([bytes]), { imageOrientation: 'none' });
  } catch {
    throw new Error('This image could not be opened; try another PNG, JPG or WebP');
  }
  try {
    canvas = document.createElement('canvas');
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext('2d', { willReadFrequently: true });
    context.drawImage(image, 0, 0);
    return { width: image.width, height: image.height,
      data: context.getImageData(0, 0, image.width, image.height).data };
  } finally {
    if (canvas) {
      canvas.width = 0;
      canvas.height = 0;
    }
    image.close();
  }
}
export const listingCache={
  get(system) {const s=localStorage.getItem(`retrobub-covers:${system}`);return s?JSON.parse(s):null;},
  set(system,value) {localStorage.setItem(`retrobub-covers:${system}`,JSON.stringify(value));},
};
