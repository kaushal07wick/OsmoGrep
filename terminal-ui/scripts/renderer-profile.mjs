import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdirSync,readFileSync,realpathSync,writeFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {dirname,resolve} from 'node:path';
import {performance} from 'node:perf_hooks';
import {spawnSync} from 'node:child_process';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {inflateSync} from 'node:zlib';

const digest=value=>createHash('sha256').update(value).digest('hex');

async function profile(bundle,output){
 assert.equal(typeof global.gc,'function','Run the worker with --expose-gc');
 const phases=[];
 const sample=async(name,extra={})=>{
  const before=process.memoryUsage();
  global.gc();await new Promise(setImmediate);global.gc();await new Promise(setImmediate);
  phases.push({name,...extra,before_gc:before,after_gc:process.memoryUsage()});
 };
 await sample('node');
 const {render,fixture,setCapabilities,intro,introDuration}=await import(pathToFileURL(bundle).href);
 setCapabilities({images:'kitty',trueColor:true,hyperlinks:false});
 await sample('imports');
 const value={...fixture(),wallTime:1797782400000};
 let started=performance.now(),frame=render(value);
 assert.ok(frame.artwork);
 await sample('first_frame',{milliseconds:performance.now()-started});
 started=performance.now();
 let frames=0;
 for(let elapsed=32;elapsed<=introDuration;elapsed+=32){frame=render({...value,elapsed});frames++;}
 await sample('intro_animation',{milliseconds:performance.now()-started,frames});
 started=performance.now();
 for(let index=0;index<96;index++)frame=render({...value,elapsed:introDuration+index*125});
 await sample('settled_orbit',{milliseconds:performance.now()-started,frames:96});
 started=performance.now();
 for(let index=0;index<120;index++)frame=render({...value,conversationStarted:true,userTurns:2,logs:[{text:'USER|Hello',level:'Info'},{text:'Hello, what can I help you build?',level:'Info'}],elapsed:30000+index*125});
 assert.equal(frame.artwork,null);
 await sample('conversation',{milliseconds:performance.now()-started,frames:120});
 const visuals={};
 for(const light of [false,true])for(const scene of ['horizon','interference','life','lorenz'])for(const [columns,rows] of [[40,20],[56,26]])for(const elapsed of [0,2500,5000,7500,introDuration,introDuration+125]){
  const png=intro.introPng(elapsed,columns,rows,light,scene),chunks=[];
  assert.equal(png.subarray(0,8).toString('hex'),'89504e470d0a1a0a');
  for(let at=8;at<png.length;){const size=png.readUInt32BE(at);assert.ok(at+12+size<=png.length);if(png.toString('ascii',at+4,at+8)==='IDAT')chunks.push(png.subarray(at+8,at+8+size));at+=12+size;}
  const pixels=inflateSync(Buffer.concat(chunks));
  assert.equal(pixels.length,(columns*12*3+1)*rows*24);
  const key=[light,scene,columns,rows,elapsed].join(':');
  visuals[key]={pixels:digest(pixels),text:digest(JSON.stringify(intro.introFrame(elapsed,columns,rows,light,scene)))};
 }
 assert.equal(Object.keys(visuals).length,96);
 assert.equal(phases.length,6);
 writeFileSync(output,JSON.stringify({scope:'Accelerated renderer workload with forced GC between phases; not default app RSS or a coding score',node:process.version,bundle_sha256:digest(readFileSync(bundle)),phases,visuals},null,2)+'\n');
}

async function main(args){
 assert.equal(args.length,2,'Usage: node renderer-profile.mjs SOURCE_ROOT NEW_OUTPUT_DIR');
 const root=realpathSync(args[0]),output=resolve(args[1]);
 mkdirSync(output,{recursive:false});
 const require=createRequire(resolve(root,'terminal-ui/package.json'));
 const {build}=require('esbuild');
 const bundle=resolve(output,'renderer.mjs');
 await build({stdin:{contents:[
  'export {render} from "./src/renderer.ts";',
  'export {fixture} from "./src/test-fixture.ts";',
  'export {setCapabilities} from "@earendil-works/pi-tui";',
  'export * as intro from "./src/intro.ts";',
  'export {introDuration} from "./src/brand.ts";',
 ].join('\n'),resolveDir:resolve(root,'terminal-ui')},bundle:true,platform:'node',format:'esm',target:'node22',minify:true,outfile:bundle,legalComments:'eof'});
 const report=resolve(output,'report.json');
 const result=spawnSync(process.execPath,['--expose-gc',fileURLToPath(import.meta.url),'--worker',bundle,report],{
  env:{PATH:process.env.PATH,HOME:output,TERM:'xterm-ghostty',TERM_PROGRAM:'ghostty'},
  encoding:'utf8',timeout:120000,maxBuffer:1024*1024,
 });
 if(result.error)throw result.error;
 assert.equal(result.status,0,result.stderr);
 const record=JSON.parse(readFileSync(report,'utf8'));
 record.source_files=Object.fromEntries(['intro.ts','scenes.ts','renderer.ts'].map(name=>[name,digest(readFileSync(resolve(root,'terminal-ui/src',name)))]));
 writeFileSync(report,JSON.stringify(record,null,2)+'\n');
 console.log(JSON.stringify({report,phases:record.phases.map(p=>({name:p.name,milliseconds:p.milliseconds,rss_mib:p.after_gc.rss/1024**2,live_arraybuffers_mib:p.after_gc.arrayBuffers/1024**2}))},null,2));
}

const args=process.argv.slice(2);
if(args[0]==='--worker')await profile(args[1],args[2]);
else await main(args);
