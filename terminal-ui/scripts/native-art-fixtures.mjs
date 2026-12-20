// Generate native raster parity vectors from the approved TypeScript source.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdirSync,writeFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {inflateSync} from 'node:zlib';
import {build} from 'esbuild';

const root=fileURLToPath(new URL('../',import.meta.url));
const {outputFiles}=await build({stdin:{contents:'export {introPng} from "./src/intro.ts"; export {orb} from "./src/activity.ts";',resolveDir:root},bundle:true,platform:'node',format:'esm',write:false});
const {introPng,orb}=await import('data:text/javascript;base64,'+Buffer.from(outputFiles[0].contents).toString('base64'));
function rgbHash(png){
 const chunks=[];
 for(let at=8;at<png.length;){const size=png.readUInt32BE(at);if(png.toString('ascii',at+4,at+8)==='IDAT')chunks.push(png.subarray(at+8,at+8+size));at+=12+size;}
 const width=png.readUInt32BE(16),height=png.readUInt32BE(20),raw=inflateSync(Buffer.concat(chunks)),hash=createHash('sha256');
 assert.equal(raw.length,(width*3+1)*height);
 for(let y=0;y<height;y++){const at=y*(width*3+1);assert.equal(raw[at],0);hash.update(raw.subarray(at+1,at+1+width*3));}
 return hash.digest('hex');
}
const cases=[];
for(const light of [false,true]){
 for(let frame=0;frame<32;frame++){
  const request={id:1,kind:'orb',x:0,y:0,width:6,height:3,elapsed:frame*125,light};
  cases.push({request,rgb_sha256:rgbHash(orb(request.elapsed,light).png)});
 }
 for(const scene of ['horizon','interference','life','lorenz'])for(const [width,height] of [[40,20],[56,26]])for(const elapsed of [0,2500,5000,7500,10000,10125]){
  const request={id:1,kind:'intro',x:0,y:0,width,height,elapsed,light,scene};
  cases.push({request,rgb_sha256:rgbHash(introPng(elapsed,width,height,light,scene))});
 }
}
assert.equal(cases.length,160);
mkdirSync(new URL('../fixtures/',import.meta.url),{recursive:true});
writeFileSync(new URL('../fixtures/native-art.json',import.meta.url),JSON.stringify(cases,null,2)+'\n');
console.log(`Recorded ${cases.length} approved RGB hashes.`);
