import {test} from 'node:test';
import assert from 'node:assert/strict';
import {setCapabilities} from '@earendil-works/pi-tui';
import {render} from './renderer.ts';
import {fixture} from './test-fixture.ts';
import {introPng} from './intro.ts';
import {orb} from './activity.ts';
import {artworkPixels} from './test-artwork.ts';

test('straight-alpha artwork clears skipped dots across frames and themes',()=>{
  for(const light of [false,true]){
    const ink=light?[65,63,59,168]:[205,198,185,168];
    for(const png of [introPng(10000,40,20,light),orb(0,light).png,orb(125,light).png]){
      const {width,height,rgba}=artworkPixels(png);
      assert.equal(rgba.readUInt32BE(0),0);
      assert.equal(rgba.readUInt32BE(rgba.length-4),0);
      if(width>36){
        assert.equal(rgba.readUInt32BE(((height/2)*width+width/2)*4),0);
        assert.ok(rgba.includes(Buffer.from(ink)));
      }
      let dots=0;
      for(let at=0;at<rgba.length;at+=4){
        if(rgba[at+3]===0)assert.equal(rgba.readUIntBE(at,3),0);
        else {
          if(width===36)assert.equal(rgba[at+3],255);
          dots++;
        }
      }
      assert.ok(dots>0);
    }
  }
});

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
   for(const row of after.rows.slice(art.y,art.y+art.height)){
     assert.ok(row.startsWith('\x1b[49m'));
     assert.doesNotMatch(row,/\x1b\[(?:4[0-8]|10[0-7])(?:;|m)/,'art uses the terminal background');
   }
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
