// Decoders supply {width, height, data: RGBA bytes}. All processing is shared with Node.
import { fixed, view } from './binary.js';
const clamp = x => Math.max(0, Math.min(255, Math.round(x)));
function validate(image) {
  if (!Number.isInteger(image.width) || !Number.isInteger(image.height) || image.width < 1 || image.height < 1
    || image.data.length !== image.width*image.height*4) throw new Error('The image could not be read');
}
function fit(w,h,mw,mh) {
  if(w<=mw && h<=mh) return [w,h];
  const aspect=w/h;
  // Pillow chooses the nearest integer that best preserves the source aspect ratio.
  const nearest=(n, other, error)=>[Math.floor(n),Math.ceil(n)].filter(v=>v>0).reduce((a,b)=>error(a,other)<=error(b,other)?a:b);
  if(mw/mh>=aspect) return [nearest(mh*aspect,mh,(x,y)=>Math.abs(aspect-x/y)),mh];
  return [mw,nearest(mw/aspect,mw,(y,x)=>Math.abs(aspect-x/y))];
}
const sinc=x=>x===0?1:Math.sin(Math.PI*x)/(Math.PI*x);
function coefficients(before,after) {
  const scale=before/after, support=3*Math.max(1,scale), filterScale=Math.max(1,scale);
  return Array.from({length:after},(_,x)=>{
    const center=(x+.5)*scale, start=Math.max(0,Math.floor(center-support+.5)), end=Math.min(before,Math.floor(center+support+.5));
    const weights=[]; let sum=0;
    for(let i=start;i<end;i++) { const d=(i-center+.5)/filterScale, value=Math.abs(d)<3?sinc(d)*sinc(d/3):0; weights.push(value); sum+=value; }
    return {start, weights:weights.map(v=>v/sum)};
  });
}
function resize(image,w,h) {
  if(image.width===w && image.height===h) return image;
  // Premultiplied alpha avoids dark fringes around transparent drawings.
  let input=new Uint8Array(image.data.length);
  for(let i=0;i<input.length;i+=4) { const a=image.data[i+3]; for(let c=0;c<3;c++) input[i+c]=Math.floor((image.data[i+c]*a+127)/255); input[i+3]=a; }
  let horizontal=new Uint8Array(w*image.height*4);
  const xs=coefficients(image.width,w), ys=coefficients(image.height,h);
  for(let y=0;y<image.height;y++) for(let x=0;x<w;x++) for(let c=0;c<4;c++) {
    const {start,weights}=xs[x]; let sum=0;
    weights.forEach((v,j)=>sum+=input[(y*image.width+start+j)*4+c]*v); horizontal[(y*w+x)*4+c]=clamp(sum);
  }
  const data=new Uint8Array(w*h*4);
  for(let y=0;y<h;y++) for(let x=0;x<w;x++) for(let c=0;c<4;c++) {
    const {start,weights}=ys[y]; let sum=0;
    weights.forEach((v,j)=>sum+=horizontal[((start+j)*w+x)*4+c]*v); data[(y*w+x)*4+c]=clamp(sum);
  }
  for(let i=0;i<data.length;i+=4) if(data[i+3] && data[i+3]!==255) for(let c=0;c<3;c++) data[i+c]=Math.min(255,Math.floor(data[i+c]*255/data[i+3]));
  return {width:w,height:h,data};
}
function pixels(image) {
  const out=new Uint8Array(image.width*image.height*2), d=view(out);
  for(let i=0;i<image.width*image.height;i++) {
    const [r,g,b,a]=image.data.subarray(i*4,i*4+4);
    d.setUint16(i*2,a<128?0:0x8000|((r>>3)<<10)|((g>>3)<<5)|(b>>3),true);
  }
  return out;
}
export function thumbnail(image,size=80) {
  validate(image);
  const art=resize(image,...fit(image.width,image.height,size,size)), out=new Uint8Array(size*size*2), p=pixels(art);
  const left=Math.floor((size-art.width)/2), top=Math.floor((size-art.height)/2);
  for(let y=0;y<art.height;y++) out.set(p.subarray(y*art.width*2,(y+1)*art.width*2),((top+y)*size+left)*2);
  return out;
}
export function consolePicture(image,width,height) {
  validate(image);
  if(![[96,64],[192,128]].some(([w,h])=>w===width && h===height)) throw new Error('Choose a board before preparing console pictures');
  const {width:w,height:h}=image, data=new Uint8Array(image.data);
  let opaque=true; for(let i=3;i<data.length;i+=4) if(data[i]<128) {opaque=false;break;}
  if(opaque) {
    // Flood-fill from each corner, using Pillow's RGB distance and threshold.
    const flat=new Uint8Array(data), marker=[255,0,254];
    for(const corner of [0,w-1,(h-1)*w,w*h-1]) {
      const color=Array.from(flat.subarray(corner*4,corner*4+3));
      if(color.every((v,c)=>v===marker[c])) continue;
      const seen=new Uint8Array(w*h), stack=[corner]; seen[corner]=1;
      while(stack.length) {
        const p=stack.pop(), at=p*4;
        if(marker.every((v,c)=>flat[at+c]===v)||color.reduce((sum,v,c)=>sum+Math.abs(v-flat[at+c]),0)>40) continue;
        for(let c=0;c<3;c++) flat[at+c]=marker[c];
        const x=p%w,y=Math.floor(p/w);
        for(const q of [x>0?p-1:-1,x<w-1?p+1:-1,y>0?p-w:-1,y<h-1?p+w:-1]) if(q>=0 && !seen[q]) {seen[q]=1;stack.push(q);}
      }
    }
    for(let i=0;i<w*h;i++) {
      const at=i*4, difference=.299*Math.abs(flat[at]-255)+.587*Math.abs(flat[at+1])+.114*Math.abs(flat[at+2]-254);
      data[at+3]=Math.round(difference)?255:0;
    }
  }
  let left=w,top=h,right=0,bottom=0;
  for(let y=0;y<h;y++) for(let x=0;x<w;x++) if(data[(y*w+x)*4+3]>=128) {left=Math.min(left,x);top=Math.min(top,y);right=Math.max(right,x+1);bottom=Math.max(bottom,y+1);}
  if(right<=left||bottom<=top) throw new Error('The picture is empty');
  const crop={width:right-left,height:bottom-top,data:new Uint8Array((right-left)*(bottom-top)*4)};
  for(let y=0;y<crop.height;y++) crop.data.set(data.subarray(((top+y)*w+left)*4,((top+y)*w+right)*4),y*crop.width*4);
  const art=resize(crop,...fit(crop.width,crop.height,width,height)), out=new Uint8Array(8+art.width*art.height*2), d=view(out);
  fixed(out,0,4,'RBI1'); d.setUint16(4,art.width,true);d.setUint16(6,art.height,true);out.set(pixels(art),8);return out;
}

// A console picture (RBI1) as a PNG file, so that the page can show it. No compression.
export function picturePng(rbi) {
  const d=view(rbi), w=d.getUint16(4,true), h=d.getUint16(6,true);
  if(String.fromCharCode(...rbi.subarray(0,4))!=='RBI1' || !w || !h || rbi.length<8+w*h*2) throw new Error('Not a console picture');
  const raw=new Uint8Array(h*(1+w*4));
  for(let y=0;y<h;y++) for(let x=0;x<w;x++) {
    const p=d.getUint16(8+(y*w+x)*2,true), at=y*(1+w*4)+1+x*4;
    for(let c=0;c<3;c++) { const v=(p>>(10-5*c))&31; raw[at+c]=(v<<3)|(v>>2); }
    raw[at+3]=p&0x8000?255:0;
  }
  const table=picturePng.table??=Array.from({length:256},(_,n)=>{for(let k=0;k<8;k++)n=n&1?0xedb88320^(n>>>1):n>>>1;return n>>>0;});
  const crc=bytes=>{let c=0xffffffff;for(const b of bytes)c=table[(c^b)&255]^(c>>>8);return (c^0xffffffff)>>>0;};
  const chunk=(type,data)=>{
    const out=new Uint8Array(12+data.length), o=view(out);
    o.setUint32(0,data.length); out.set([...type].map(ch=>ch.charCodeAt(0)),4); out.set(data,8);
    o.setUint32(8+data.length,crc(out.subarray(4,8+data.length))); return out;
  };
  const header=new Uint8Array(13), hd=view(header);
  hd.setUint32(0,w); hd.setUint32(4,h); header.set([8,6,0,0,0],8);
  // zlib stream of stored blocks.
  const blocks=Math.ceil(raw.length/65535), data=new Uint8Array(2+raw.length+blocks*5+4), z=view(data);
  data.set([0x78,0x01]); let at=2, a=1, b=0;
  for(let i=0;i<raw.length;i+=65535) {
    const part=raw.subarray(i,i+65535);
    data[at]=i+65535>=raw.length?1:0; z.setUint16(at+1,part.length,true); z.setUint16(at+3,~part.length&0xffff,true);
    data.set(part,at+5); at+=5+part.length;
  }
  for(const v of raw) { a=(a+v)%65521; b=(b+a)%65521; }
  z.setUint32(at,((b<<16)|a)>>>0);
  const parts=[new Uint8Array([137,80,78,71,13,10,26,10]),chunk('IHDR',header),chunk('IDAT',data),chunk('IEND',new Uint8Array())];
  const png=new Uint8Array(parts.reduce((n,p)=>n+p.length,0)); let o=0;
  for(const p of parts) { png.set(p,o); o+=p.length; }
  return png;
}
