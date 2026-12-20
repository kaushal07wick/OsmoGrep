import {test} from 'node:test';
import assert from 'node:assert/strict';
import {introDuration} from './brand.ts';
import {introFrame,introPng,releaseIntro} from './intro.ts';
import {render} from './renderer.ts';
import {fixture} from './test-fixture.ts';
import {setCapabilities} from '@earendil-works/pi-tui';

test('animation scratch cannot overwrite a settled pose after replay or a theme change',()=>{
 for(const light of [false,true]){
  releaseIntro();
  const png=Buffer.from(introPng(introDuration+125,56,26,light));
  const rows=introFrame(introDuration+125,56,26,light);
  introPng(5000,56,26,light,'life');
  introFrame(4500,56,26,light,'lorenz');
  introPng(introDuration,56,26,!light);
  assert.deepEqual(introPng(introDuration+125,56,26,light),png);
  assert.deepEqual(introFrame(introDuration+125,56,26,light),rows);
 }
 releaseIntro();
});

test('reused scanlines leave earlier returned PNGs intact across sizes and themes',()=>{
 releaseIntro();
 const image=introPng(5000,40,20),saved=Buffer.from(image);
 for(const [width,height,light] of [[56,26,true],[36,16,false],[40,20,false]] as const){
  introPng(6000,width,height,light,'interference');
  assert.deepEqual(image,saved);
 }
 assert.deepEqual(introPng(5000,40,20),saved);
 releaseIntro();
});

test('a new chat recreates identical artwork after the prior conversation releases it',()=>{
 try{
  setCapabilities({images:'kitty',trueColor:true,hyperlinks:false});
  const view={...fixture(),elapsed:introDuration+125};
  const before=render(view);
  assert.ok(before.artwork);
  const conversation=render({...view,conversationStarted:true,userTurns:2,running:true});
  assert.equal(conversation.artwork,null);
  assert.deepEqual(render(view),before);
 }finally{
  releaseIntro();
  setCapabilities({images:null,trueColor:true,hyperlinks:false});
 }
});
