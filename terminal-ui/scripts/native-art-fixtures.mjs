// Generate native raster parity vectors from the approved TypeScript source.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdirSync,writeFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {artworkPixels} from '../src/test-artwork.ts';
import {build} from 'esbuild';

const root=fileURLToPath(new URL('../',import.meta.url));
const {outputFiles}=await build({stdin:{contents:'export {introPng,introFrame} from "./src/intro.ts"; export {orb} from "./src/activity.ts";',resolveDir:root},bundle:true,platform:'node',format:'esm',write:false});
const {introPng,introFrame,orb}=await import('data:text/javascript;base64,'+Buffer.from(outputFiles[0].contents).toString('base64'));
function rgbaHash(png){
 return createHash('sha256').update(artworkPixels(png).rgba).digest('hex');
}
const cases=[];
function textHash(rows) {
  return createHash('sha256').update(rows.join('\n')).digest('hex');
}
for(const light of [false,true]){
 for(let frame=0;frame<32;frame++){
  const request={id:1,kind:'orb',x:0,y:0,width:6,height:3,elapsed:frame*125,light};
  cases.push({request,rgba_sha256:rgbaHash(orb(request.elapsed,light).png),text_sha256:textHash(orb(request.elapsed,light).rows)});
 }
 for(const scene of ['horizon','interference','life','lorenz'])for(const [width,height] of [[40,20],[56,26]])for(const elapsed of [0,2500,5000,7500,10000,10125]){
  const request={id:1,kind:'intro',x:0,y:0,width,height,elapsed,light,scene};
  cases.push({request,rgba_sha256:rgbaHash(introPng(elapsed,width,height,light,scene)),text_sha256:textHash(introFrame(elapsed,width,height,light,scene))});
 }
}
assert.equal(cases.length,160);
mkdirSync(new URL('../fixtures/',import.meta.url),{recursive:true});
writeFileSync(new URL('../fixtures/native-art.json',import.meta.url),JSON.stringify(cases,null,2)+'\n');
console.log(`Recorded ${cases.length} approved pixel and text frames.`);
