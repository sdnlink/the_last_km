// Package the committed Auto Monitor vector renderings without platform image tools.
import {readFile,writeFile} from 'node:fs/promises';
const root=new URL('../crates/auto-monitor-desktop/icons/',import.meta.url);
const sizes=[32,128,256,512,1024];
const pngs=new Map(await Promise.all(sizes.map(async size=>[size,await readFile(new URL(`${size}.png`,root))])));
const entries=[32,128,256];const header=Buffer.alloc(6+16*entries.length);header.writeUInt16LE(1,2);header.writeUInt16LE(entries.length,4);let offset=header.length;
for(const [i,size] of entries.entries()){const png=pngs.get(size),pos=6+16*i;header[pos]=header[pos+1]=size===256?0:size;header.writeUInt16LE(1,pos+4);header.writeUInt16LE(32,pos+6);header.writeUInt32LE(png.length,pos+8);header.writeUInt32LE(offset,pos+12);offset+=png.length;}
await writeFile(new URL('icon.ico',root),Buffer.concat([header,...entries.map(size=>pngs.get(size))]));
const chunks=[];for(const [type,size] of [['icp5',32],['ic07',128],['ic08',256],['ic09',512],['ic10',1024]]){const png=pngs.get(size),chunk=Buffer.alloc(8);chunk.write(type);chunk.writeUInt32BE(png.length+8,4);chunks.push(chunk,png);}
const icns=Buffer.alloc(8);icns.write('icns');icns.writeUInt32BE(8+chunks.reduce((n,b)=>n+b.length,0),4);await writeFile(new URL('icon.icns',root),Buffer.concat([icns,...chunks]));
