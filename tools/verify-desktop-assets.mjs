// Follow actual module imports so a missing embedded module fails before desktop compilation.
import {readFile,readdir} from 'node:fs/promises';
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
// Platform-specific Tauri overlays must not silently select an older UI bundle.
for(const name of await readdir(path.dirname(configFile))){
 if(!/^tauri\..+\.conf\.json$/.test(name))continue;
 const overlay=JSON.parse(await readFile(path.join(path.dirname(configFile),name),'utf8'));
 if(overlay.build?.frontendDist||overlay.build?.devUrl)throw Error(`${name} overrides the shared frontend`);
}
const http=await readFile(path.join(root,'crates/auto-monitor-web/src/http.rs'),'utf8');
for(const name of ['index.html','style.css','app.js','workspace-ui.js','agent-ui.js','layout.js','localization.js']){
 const source=embedded.get(name);
 if(!source||!http.includes(`include_str!("../../../web/${name}")`))throw Error(`${name} is not shared by desktop and HTTP entry points`);
}
console.log(JSON.stringify({passed:true,embedded_assets:assets.size,shared_frontend:['linux','windows','macos','http']}));
