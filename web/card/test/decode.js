import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
export const PYTHON='/srv/storage/gamebub/tools/venv-games/bin/python';
export function pillowDecoder() {
  const child=spawn(PYTHON,[fileURLToPath(new URL('./pillow_decode.py',import.meta.url))],{env:{...process.env,PYTHONDONTWRITEBYTECODE:'1'},stdio:['pipe','pipe','inherit']});
  const pending=new Map();let id=0;
  createInterface({input:child.stdout}).on('line',line=>{
    const response=JSON.parse(line),p=pending.get(response.id);pending.delete(response.id);
    if(response.error) p.reject(new Error(response.error));else p.resolve({...response,data:new Uint8Array(Buffer.from(response.data,'base64'))});
  });
  child.on('exit',()=>{for(const p of pending.values())p.reject(new Error('Test decoder stopped'));pending.clear();});
  return {
    decode(bytes) {return new Promise((resolve,reject)=>{pending.set(++id,{resolve,reject});child.stdin.write(JSON.stringify({id,bytes:Buffer.from(bytes).toString('base64')})+'\n');});},
    close() {child.stdin.end();},
  };
}
