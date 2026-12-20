import {test} from 'node:test';
import assert from 'node:assert/strict';
import {setCapabilities} from '@earendil-works/pi-tui';
import {render} from './renderer.ts';
import {fixture} from './test-fixture.ts';

test('native artwork requests preserve all layout, labels and hit areas',()=>{
 try{
  setCapabilities({images:'kitty',trueColor:true,hyperlinks:false});
  for(const light of [false,true])for(const running of [false,true]){
   const view={...fixture(),theme:light?'light':'dark',running,phase:'thinking',elapsed:5000};
   const before=render(view),after=render({...view,nativeArtwork:true});
   assert.equal(after.nativeArt?.length,1);
   const art=after.nativeArt![0]!;
   assert.equal(art.kind,running?'orb':'intro');
   assert.equal(art.light,light);
   assert.deepEqual(after.rows,before.rows);
   assert.deepEqual(after.controls,before.controls);
   assert.deepEqual(after.input,before.input);
   assert.deepEqual(after.cursor,before.cursor);
   assert.deepEqual(after.images,before.images.filter(image=>image.id!==art.id));
  }
 }finally{setCapabilities({images:null,trueColor:true,hyperlinks:false});}
});

test('terminals without Kitty keep the approved text fallback',()=>{
 setCapabilities({images:null,trueColor:true,hyperlinks:false});
 const view=fixture();
 assert.deepEqual(render({...view,nativeArtwork:true}),render(view));
});
