// Keep installer metadata and all native programs on the same workspace version.
import {readFile,readdir} from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const manifest=await readFile(path.join(root,'Cargo.toml'),'utf8');
const version=manifest.split('[workspace.package]')[1]?.split('\n[')[0]?.match(/^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"/m)?.[1];
if(!version)throw Error('Missing workspace application version');
if(process.argv.length>2){
 const [flag,tag,...extra]=process.argv.slice(2);
 if(flag!=='--release-tag'||extra.length||!tag)throw Error('Usage: node tools/verify-app-version.mjs [--release-tag desktop-vX.Y.Z|vX.Y.Z]');
 if(tag!==`desktop-v${version}`&&tag!==`v${version}`)throw Error(`Release tag ${tag} must match application version ${version}`);
}
for(const crate of await readdir(path.join(root,'crates'))){const text=await readFile(path.join(root,'crates',crate,'Cargo.toml'),'utf8');if(!/^version\.workspace\s*=\s*true$/m.test(text))throw Error(`${crate} does not inherit workspace version`);}
const tauri=JSON.parse(await readFile(path.join(root,'crates/auto-monitor-desktop/tauri.conf.json'),'utf8'));
if(tauri.version!==version)throw Error('Tauri installer version differs from native application version');
const baseline=JSON.parse(await readFile(path.join(root,'tools/upgrade-baseline.json'),'utf8'));
const parts=value=>value.split('.').map(Number);const candidate=parts(version),old=parts(baseline.version);
if(!candidate.some((value,index)=>value!==old[index]&&candidate.slice(0,index).every((v,i)=>v===old[i])&&value>old[index]))throw Error('Upgrade baseline must be older than the current version');
console.log(JSON.stringify({version,upgrade_from:baseline.version,passed:true}));
