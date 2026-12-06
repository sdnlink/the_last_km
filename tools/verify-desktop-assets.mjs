// Follow actual module imports so a missing embedded module fails before desktop compilation.
import {readFile} from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const configFile=path.join(root,'crates/auto-monitor-desktop/tauri.conf.json');
const config=JSON.parse(await readFile(configFile,'utf8'));
const assets=new Set(config.build.frontendDist.map(value=>path.resolve(path.dirname(configFile),value)));
for(const asset of assets){
 await readFile(asset);
 if(!asset.endsWith('.js'))continue;
 const text=await readFile(asset,'utf8');
 for(const match of text.matchAll(/\b(?:import|export)\s+(?:[^;'"\n]*?\sfrom\s*)?['"](\.[^'"]+)['"]/g)){
  const dependency=path.resolve(path.dirname(asset),match[1]);
  if(!assets.has(dependency))throw new Error(`${path.relative(root,asset)} imports ${match[1]}, missing from Tauri frontendDist`);
 }
}
console.log(JSON.stringify({passed:true,embedded_assets:assets.size}));
