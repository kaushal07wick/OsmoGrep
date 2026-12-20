import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {spawn} from 'node:child_process';
import {chmod, mkdir, mkdtemp, readFile, readdir, realpath, rm, writeFile} from 'node:fs/promises';
import {writeFileSync,linkSync,symlinkSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {checksumFor, ensureBinary, targetFor} from './native.mjs';

test('Unix launcher replaces its PID and preserves arguments, environment, directory and exit status',
  {skip:process.platform==='win32',timeout:10000},async()=>{
  const root=await mkdtemp(join(tmpdir(),'osmogrep-npm-exec-'));
  try{
    const {version}=JSON.parse(await readFile(new URL('./package.json',import.meta.url),'utf8'));
    const directory=join(root,'osmogrep','npm',version,targetFor(process.platform,process.arch));
    await mkdir(directory,{recursive:true});
    const binary=join(directory,'osmogrep');
    await writeFile(binary,'#!/bin/sh\nprintf "%s\\n" "$$" "$1" "$2" "$OSMOGREP_NPM_TEST" "$PWD"\nexit 17\n');
    await chmod(binary,0o755);
    const child=spawn(process.execPath,[fileURLToPath(new URL('./bin/osmogrep.mjs',import.meta.url)),'spaces and $symbols','λ'],{
      cwd:root,env:{...process.env,XDG_CACHE_HOME:root,OSMOGREP_NPM_TEST:'preserved'},stdio:['ignore','pipe','pipe'],
    });
    let stdout='',stderr='';
    child.stdout.on('data',chunk=>stdout+=chunk);child.stderr.on('data',chunk=>stderr+=chunk);
    const code=await new Promise((resolve,reject)=>{child.once('error',reject);child.once('close',resolve);});
    assert.equal(code,17,stderr);
    const lines=stdout.trim().split('\n');
    assert.equal(lines[0],String(child.pid),'A waiting Node launcher must not remain as the parent');
    assert.deepEqual(lines.slice(1,4),['spaces and $symbols','λ','preserved']);
    assert.equal(await realpath(lines[4]),await realpath(root));
    await writeFile(binary,'#!/bin/sh\nkill -TERM "$$"\n');
    const signaled=spawn(process.execPath,[fileURLToPath(new URL('./bin/osmogrep.mjs',import.meta.url))],{
      cwd:root,env:{...process.env,XDG_CACHE_HOME:root},stdio:'ignore',
    });
    const status=await new Promise((resolve,reject)=>{signaled.once('error',reject);signaled.once('close',(code,signal)=>resolve([code,signal]));});
    assert.deepEqual(status,[null,'SIGTERM']);
  }finally{await rm(root,{recursive:true,force:true});}
});

test('platform selection matches the three published Rust targets',()=>{
  assert.equal(targetFor('darwin','arm64'),'aarch64-apple-darwin');
  assert.throws(()=>targetFor('darwin','x64'),/Install from source/);
  assert.equal(targetFor('linux','x64'),'x86_64-unknown-linux-gnu');
  assert.equal(targetFor('win32','x64'),'x86_64-pc-windows-msvc');
  assert.throws(()=>targetFor('linux','arm64'),/No prebuilt/);
});

test('checksum names must match the selected release asset',()=>{
  const hash='a'.repeat(64);
  assert.equal(checksumFor(`${hash}  binary.tar.gz`,'binary.tar.gz'),hash);
  assert.throws(()=>checksumFor(`${hash}  different.tar.gz`,'binary.tar.gz'),/does not identify/);
});

test('first launch verifies bytes, caches outside the package, and later launches work offline',async()=>{
  const cacheRoot=await mkdtemp(join(tmpdir(),'osmogrep-npm-'));
  try {
    const bytes=Buffer.from('controlled release archive'), hash=createHash('sha256').update(bytes).digest('hex');
    const calls=[];
    const fetchImpl=async url=>{calls.push(url);return new Response(url.endsWith('.sha256')?hash:bytes);};
    const options={version:'0.3.15',platform:'darwin',arch:'arm64',cacheRoot,fetchImpl,
      extract: (_archive,directory,name)=>writeFileSync(join(directory,name),'native binary')};
    const binary=await ensureBinary(options);
    assert.equal(await readFile(binary,'utf8'),'native binary');
    assert.equal(calls.length,2);
    assert.equal(await ensureBinary({...options,fetchImpl:()=>{throw Error('offline');}}),binary);
    assert.deepEqual(await readdir(join(binary,'..')),['osmogrep']);
    await assert.rejects(ensureBinary({...options,version:'../escape'}),/Invalid/);
  } finally {await rm(cacheRoot,{recursive:true,force:true});}
});

test('bad hashes and linked executables never reach the installed cache',async()=>{
  const cacheRoot=await mkdtemp(join(tmpdir(),'osmogrep-npm-invalid-'));
  try {
    const bytes=Buffer.from('fixture');let extracted=false;
    const options={version:'0.3.15',platform:'darwin',arch:'arm64',cacheRoot,
      fetchImpl:async url=>new Response(url.endsWith('.sha256')?'a'.repeat(64):bytes),
      extract:()=>{extracted=true;}};
    await assert.rejects(ensureBinary(options),/checksum mismatch/);
    assert.equal(extracted,false);
    await assert.rejects(ensureBinary({...options,
      fetchImpl:async url=>new Response(url.endsWith('.sha256')?createHash('sha256').update(bytes).digest('hex'):bytes),
      extract:(_archive,directory,name)=>{
        writeFileSync(join(directory,'outside'),'linked file');
        linkSync(join(directory,'outside'),join(directory,name));
      },
    }),/regular file/);
    if(process.platform!=='win32') await assert.rejects(ensureBinary({...options,
      fetchImpl:async url=>new Response(url.endsWith('.sha256')?createHash('sha256').update(bytes).digest('hex'):bytes),
      extract:(_archive,directory,name)=>symlinkSync(join(directory,'outside'),join(directory,name)),
    }),/regular file/);
  } finally {await rm(cacheRoot,{recursive:true,force:true});}
});

test('missing release assets fail clearly without unpacking or retrying a 404',async()=>{
  const cacheRoot=await mkdtemp(join(tmpdir(),'osmogrep-npm-missing-'));let requests=0;
  try {
    await assert.rejects(ensureBinary({version:'0.3.15',platform:'darwin',arch:'arm64',cacheRoot,
      fetchImpl:async()=>{requests++;return new Response('missing',{status:404});},
      extract:()=>assert.fail('A missing release cannot be unpacked'),
    }),/HTTP 404/);
    assert.equal(requests,1);
  } finally {await rm(cacheRoot,{recursive:true,force:true});}
});
