import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {artworkPixels} from './test-artwork.ts';
import {orb} from './activity.ts';

test('all 32 frames preserve the exact approved original orb pixels', () => {
  const hash = createHash('sha256');
  for (let frame = 0; frame < 32; frame++) {
    const png = orb(frame * 125).png;
    const {width,height,rgba}=artworkPixels(png);
    // Preserve the original RGB scanline hash, including each row's filter byte.
    const original=Buffer.alloc((width*3+1)*height);
    for(let y=0;y<height;y++)for(let x=0;x<width;x++){
      const at=(y*width+x)*4;
      const color=rgba.readUIntBE(at,3);
      assert.equal(rgba[at+3],color===0?0:255);
      original.writeUIntBE(color,y*(width*3+1)+1+x*3,3);
    }
    hash.update(original);
  }
  // Captured from the original preview explicitly approved on November 15.
  assert.equal(hash.digest('hex'), 'a3b43887add5d637c4e698941af685c9d444dbb24d50aada92f4f1e521c763dd');
  assert.strictEqual(orb(4000), orb(0));
  assert.strictEqual(orb(2000, false, true), orb(0));
});
