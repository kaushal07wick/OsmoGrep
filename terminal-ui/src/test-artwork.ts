import assert from 'node:assert/strict';
import {crc32,inflateSync} from 'node:zlib';

// Our artwork encoder writes unfiltered RGBA8 scanlines. Keep alpha in comparisons.
export function artworkPixels(png:Buffer){
  assert.equal(png.subarray(0,8).toString('hex'),'89504e470d0a1a0a');
  assert.equal(png[24],8);
  assert.equal(png[25],6);
  const width=png.readUInt32BE(16),height=png.readUInt32BE(20);
  const data:Buffer[]=[];
  for(let offset=8;offset<png.length;){
    const size=png.readUInt32BE(offset);
    const end=offset+8+size;
    assert.equal(crc32(png.subarray(offset+4,end)),png.readUInt32BE(end));
    if(png.toString('ascii',offset+4,offset+8)==='IDAT')data.push(png.subarray(offset+8,end));
    offset=end+4;
  }
  const raw=inflateSync(Buffer.concat(data)),stride=width*4+1;
  assert.equal(raw.length,stride*height);
  const rgba=Buffer.alloc(width*height*4);
  for(let y=0;y<height;y++){
    assert.equal(raw[y*stride],0);
    raw.copy(rgba,y*width*4,y*stride+1,(y+1)*stride);
  }
  return {width,height,rgba};
}
