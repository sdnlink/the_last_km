// Inspect the actual PE delivered to users, not a source-level flag assertion.
import assert from 'node:assert/strict';
import {readFile,mkdir,writeFile} from 'node:fs/promises';
import {createHash} from 'node:crypto';
const file=process.argv[2]||'target/release/auto-monitor-desktop.exe';
const binary=await readFile(file);assert.equal(binary.toString('ascii',0,2),'MZ');const pe=binary.readUInt32LE(0x3c);assert.equal(binary.toString('ascii',pe,pe+4),'PE\0\0');
const optional=pe+24;assert.equal(binary.readUInt16LE(optional+68),2,'Desktop EXE must use Windows GUI subsystem');
const icons={};for(const size of [32,128,256]){const png=await readFile(new URL(`../crates/auto-monitor-desktop/icons/${size}.png`,import.meta.url));assert(binary.includes(png),`Missing Auto Monitor ${size}px Windows resource`);icons[size]=createHash('sha256').update(png).digest('hex');}
await mkdir('artifacts/native-desktop',{recursive:true});await writeFile('artifacts/native-desktop/windows-executable.json',JSON.stringify({file,subsystem:'Windows GUI',icons,sha256:createHash('sha256').update(binary).digest('hex')},null,2));
console.log('Windows GUI subsystem and Auto Monitor icon resources verified');
