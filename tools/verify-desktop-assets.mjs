// Follow actual module imports so a missing embedded module fails before desktop compilation.
import {readFile} from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const configFile=path.join(root,'crates/auto-monitor-desktop/tauri.conf.json');
const config=JSON.parse(await readFile(configFile,'utf8'));
const assets=new Set(config.build.frontendDist.map(value=>path.resolve(path.dirname(configFile),value)));
// An explicit Tauri asset list embeds each source under its filename.
const embedded=new Map();
for(const asset of assets){const name=path.basename(asset);if(embedded.has(name))throw new Error(`Duplicate embedded filename: ${name}`);embedded.set(name,asset);}
for(const asset of assets){
 await readFile(asset);
 if(!asset.endsWith('.js'))continue;
 const text=await readFile(asset,'utf8');
 for(const match of text.matchAll(/\b(?:import|export)\s+(?:[^;'"\n]*?\sfrom\s*)?['"](\.[^'"]+)['"]/g)){
  const dependency=new URL(match[1],`https://asset.local/${path.basename(asset)}`).pathname.slice(1);
  if(!embedded.has(dependency))throw new Error(`${path.relative(root,asset)} imports ${match[1]}, missing from Tauri frontendDist`);
 }
}
console.log(JSON.stringify({passed:true,embedded_assets:assets.size}));
