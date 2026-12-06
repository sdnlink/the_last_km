import {mkdir,writeFile,readFile} from 'node:fs/promises';
await mkdir('artifacts',{recursive:true});
// CLI bundle overrides leave ordinary local builds unchanged. Signing secrets are
// handled by the platform job and never written into this public configuration.
const icons='crates/auto-monitor-desktop/gen/package-icons';await mkdir(icons,{recursive:true});
const png=await readFile('crates/auto-monitor-desktop/icons/icon.png');
const ico=Buffer.alloc(22);ico.writeUInt16LE(1,2);ico.writeUInt16LE(1,4);ico[6]=32;ico[7]=32;ico.writeUInt16LE(1,10);ico.writeUInt16LE(32,12);ico.writeUInt32LE(png.length,14);ico.writeUInt32LE(22,18);await writeFile(icons+'/icon.ico',Buffer.concat([ico,png]));
const icns=Buffer.alloc(16);icns.write('icns');icns.writeUInt32BE(16+png.length,4);icns.write('icp5',8);icns.writeUInt32BE(8+png.length,12);await writeFile(icons+'/icon.icns',Buffer.concat([icns,png]));
const config={bundle:{active:true,icon:[`gen/package-icons/icon.${process.platform==='win32'?'ico':'icns'}`],...(process.platform==='win32'?{windows:{nsis:{installMode:'currentUser'}}}:{})}};
await writeFile('artifacts/package-config.json',JSON.stringify(config,null,2));
