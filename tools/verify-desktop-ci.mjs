// Run the real Tauri WebView twice, keeping the same checkpoint between launches.
import {spawn} from 'node:child_process';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {createHash} from 'node:crypto';
const binary=path.resolve(process.argv[2]||`target/debug/auto-monitor-desktop${process.platform==='win32'?'.exe':''}`);
const root=path.resolve(process.env.AUTO_MONITOR_DESKTOP_ACCEPTANCE||'artifacts/native-desktop');
const work=path.join(root,'work'),data=path.join(root,'data');await mkdir(work,{recursive:true});
for(const phase of [1,2]){
 await writeFile(path.join(root,'config.json'),JSON.stringify({phase,node:process.execPath,work}));
 const child=spawn(binary,['--data-dir',data],{env:{...process.env,AUTO_MONITOR_DESKTOP_ACCEPTANCE:root},stdio:['ignore','pipe','pipe']});let output='';child.stdout.on('data',b=>output+=b);child.stderr.on('data',b=>output+=b);
 const code=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>{child.kill();reject(Error(`Desktop phase ${phase} timed out: ${output}`));},90000);child.on('error',e=>{clearTimeout(timer);reject(e);});child.on('exit',code=>{clearTimeout(timer);resolve(code);});});
 await writeFile(path.join(root,`phase-${phase}.log`),output);
 const receipt=JSON.parse(await readFile(path.join(root,`phase-${phase}.json`),'utf8'));
 if(code!==0||receipt.result.passed!==true)throw Error(JSON.stringify({phase,code,receipt,output}));
 const calls=await readFile(path.join(work,'calls'),'utf8');if(calls!==(phase===1?'one\n':'one\ntwo\n'))throw Error(`Duplicate or missing execution: ${calls}`);
 const task=JSON.parse(await readFile(path.join(data,'native-tasks/task-1.json'),'utf8'));if(task.task.status!==(phase===1?'Paused':'Succeeded'))throw Error('Persisted status does not match UI');
 console.log(`Native ${process.platform} phase ${phase} accepted: ${receipt.result.observed.join(', ')}`);
}
await writeFile(path.join(root,'binary.json'),JSON.stringify({binary,sha256:createHash('sha256').update(await readFile(binary)).digest('hex'),platform:process.platform,at:new Date().toISOString()},null,2));
