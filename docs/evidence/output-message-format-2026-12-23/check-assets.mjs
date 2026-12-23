import {readFile,readdir,writeFile,stat} from 'node:fs/promises';import {brotliDecompressSync} from 'node:zlib';import {createHash} from 'node:crypto';
const root=process.cwd(),core=await readFile('dist/native/linux-x86_64/libexec/auto-monitor-desktop-core'),base='target/desktop-local/x86_64-unknown-linux-gnu/debug/build',results={};
for(const name of ['workspace-ui.js','supervision-ui.js','style.css']){
 const source=await readFile('web/'+name),matching=[];
 for(const build of await readdir(base)){if(!build.startsWith('auto-monitor-desktop-'))continue;const dir=base+'/'+build+'/out/tauri-codegen-assets';let files;try{files=await readdir(dir);}catch{continue;}
 for(const file of files){const path=dir+'/'+file;let data;try{data=await readFile(path);if(brotliDecompressSync(data).equals(source))matching.push({path,embedded_in_core:core.includes(data)});}catch{}}
 }
 if(!matching.some(m=>m.embedded_in_core))throw Error(name+' missing');results['web/'+name]={sha256:createHash('sha256').update(source).digest('hex'),matching};
}
results.artifacts={};for(const path of ['dist/native/linux-x86_64/AutoMonitor-x86_64.run','dist/native/linux-x86_64/libexec/auto-monitor-desktop-core'])results.artifacts[path]={bytes:(await stat(path)).size,sha256:createHash('sha256').update(await readFile(path)).digest('hex')};
await writeFile('/tmp/am-output-format-recovery/embedded-assets.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results,null,2));
