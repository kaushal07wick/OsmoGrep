// Preserve the approved startup view independently of the Rust implementation.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {inflateSync} from 'node:zlib';
import {build} from 'esbuild';

const {outputFiles}=await build({stdin:{contents:'export {render} from "./src/renderer.ts"; export {fixture} from "./src/test-fixture.ts"; export {setCapabilities} from "@earendil-works/pi-tui";',resolveDir:fileURLToPath(new URL('../',import.meta.url))},bundle:true,platform:'node',format:'esm',write:false});
const folder=mkdtempSync(join(tmpdir(),'osmogrep-bootstrap-reference-'));
try {
const bundle=join(folder,'reference.mjs');
writeFileSync(bundle,outputFiles[0].contents);
const {render,fixture,setCapabilities}=await import(pathToFileURL(bundle).href);
setCapabilities({images:'kitty',trueColor:true,hyperlinks:false});
const digest=value=>createHash('sha256').update(value).digest('hex');
const cases=[];
function add(name,changes){
 const view={...fixture(),nativeArtwork:true,introScene:'horizon',introElapsed:10000,...changes};
 const frame=render(view);
 const pictures=frame.images.map(image=>{
  let encoded='';for(const match of image.sequence.matchAll(/\x1b_G[^;]*;([^\x1b]*)\x1b\\/g))encoded+=match[1];
  const png=Buffer.from(encoded,'base64');assert.equal(png.subarray(0,8).toString('hex'),'89504e470d0a1a0a');
  const picture={id:image.id%128,x:image.x,y:image.y,width:png.readUInt32BE(16),height:png.readUInt32BE(20),placement:image.placement?.replaceAll(`i=${image.id}`,`i=${image.id%128}`)??null};
  if(image.id%128===126){
   const chunks=[];for(let at=8;at<png.length;){const n=png.readUInt32BE(at);if(png.toString('ascii',at+4,at+8)==='IDAT')chunks.push(png.subarray(at+8,at+8+n));at+=n+12;}
   const raw=inflateSync(Buffer.concat(chunks)),hash=createHash('sha256');assert.equal(raw.length,(picture.width*3+1)*picture.height);
   for(let y=0;y<picture.height;y++){const at=y*(picture.width*3+1);assert.equal(raw[at],0);hash.update(raw.subarray(at+1,at+1+picture.width*3));}
   picture.rgb_sha256=hash.digest('hex');
  }else picture.png_sha256=digest(png);
  return picture;
 });
 frame.images=[];
 for(const art of frame.nativeArt??[])art.id%=128;
 cases.push({name,view,frame,pictures});
}
for(const theme of ['dark','light'])for(const density of ['compact','standard','spacious'])for(const [width,height] of [[7,4],[32,14],[40,20],[80,24],[160,44]])add(`${theme}-${density}-${width}x${height}`,{theme,density,width,height});
for(const theme of ['dark','light']){
 for(const input of ['hello','界🙂 abc','a\tb','first\nsecond\nthird','word '.repeat(80)])add(`${theme}-input-${input.slice(0,12)}`,{theme,input,cursor:Array.from(input).length});
 add(`${theme}-selection`,{theme,input:'select these words',cursor:12,selection:[2,12]});
 add(`${theme}-account`,{theme,account:{id:'fixture',name:'Kaushal',avatar:null},statusEntries:[{id:'model',value:'test-model'},{id:'directory',value:'~/work/project'}],provider:'ollama'});
 add(`${theme}-path-crop`,{theme,width:80,cwd:'~/Desktop/workspace/personal/project',statusEntries:[{id:'model',value:'test-model'},{id:'tokens',value:'12,345 tokens'},{id:'directory',value:'~/Desktop/workspace/personal/project'}],provider:'openai',shortcuts:{agents:'super+left','sessions-fallback':'ctrl+s'}});
 add(`${theme}-reduced`,{theme,preferences:{status_fields:[],ambient_art:true,reduce_motion:true}});
 add(`${theme}-no-art`,{theme,preferences:{status_fields:[],ambient_art:false,reduce_motion:false}});
 for(const width of [32,160])for(const count of [1,3,80])add(`${theme}-editor-notices-${width}-${count}`,{theme,width,logs:Array.from({length:count},(_,i)=>({level:'Info',kind:'Output',text:i%2?'· Selected input.':'· Cleared input.'}))});
}
const log = text => ({level:'Info', kind:'Output', text});
for (const theme of ['dark', 'light']) {
  const chat = {theme, width: 84, height: 28, userTurns: 1, conversationStarted: true};
  const prompt = ['· Cleared input.', 'USER|hello!'].map(log);
  const working = {...chat, logs: prompt, running:true, phase:'thinking', runElapsed:7300};
  const reply = [...prompt, log('Hey 👋'), log('How can I help today?'), log('· Finished in 79.4s')];
  add(theme + '-starting', {...working, phase:'starting', runElapsed:40});
  add(theme + '-thinking', working);
  add(theme + '-stream', {...working, streaming:true, streamingStart:prompt.length, stream:'The answer is'});
  add(theme + '-stream-lines', {...working, logs:[...prompt,log('Hey 👋')], streaming:true, streamingStart:prompt.length, stream:'How can I help'});
  add(theme + '-reply', {...chat, logs:reply});
  add(theme + '-second', {...chat, logs:[...reply,log('USER|thanks'),log('You are welcome!')], userTurns:2, elapsed:125000});
  add(theme + '-thinking-reduced', {...working, preferences:{reduce_motion:true}, runElapsed:69000, transparentInput:true});
}
assert.equal(cases.length,76);
setCapabilities({images:null,trueColor:true,hyperlinks:false});
for (const test of cases) {
  const plain = render(test.view);
  assert.equal(plain.images.length, 0);
  test.plain_sha256 = digest(plain.rows.join('\n'));
}
writeFileSync(new URL('../fixtures/native-bootstrap.json',import.meta.url),JSON.stringify(cases,null,2)+'\n');
console.log(`Recorded ${cases.length} approved native frames.`);

} finally {rmSync(folder,{recursive:true,force:true});}
