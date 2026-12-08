// Exercise command and AI delivery across real Tauri restarts; model calls use a local controlled peer.
import {spawn,execFileSync} from 'node:child_process';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {fileURLToPath} from 'node:url';
const binary=path.resolve(process.argv[2]||`target/debug/auto-monitor-desktop${process.platform==='win32'?'.exe':''}`);
const root=path.resolve(process.env.AUTO_MONITOR_DESKTOP_ACCEPTANCE||'artifacts/native-desktop');
const work=path.join(root,'work'),data=path.join(root,'data'),project=path.join(root,'project');await mkdir(work,{recursive:true});await mkdir(project,{recursive:true});
const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8',windowsHide:true}).trim();
git('init','-b','main');git('config','user.name','原生桌面验收');git('config','user.email','native-test@localhost');
await writeFile(path.join(project,'README.md'),'initial\n');await writeFile(path.join(project,'index.html'),"<!doctype html><html><body style=\"margin:0\"><input style=\"position:absolute;left:20px;top:20px;width:240px;height:40px\"><button style=\"position:absolute;left:20px;top:90px;width:240px;height:50px\" onclick=\"document.querySelector('output').textContent='Hello '+document.querySelector('input').value\">Apply</button><output style=\"position:absolute;left:20px;top:180px\">Ready</output></body></html>");await writeFile(path.join(project,'.gitattributes'),'app.txt text eol=lf\n');await mkdir(path.join(project,'tests'),{recursive:true});await writeFile(path.join(project,'tests/delivery.test.cjs'),"const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs');test('delivery',()=>assert.equal(fs.readFileSync('app.txt','utf8'),'delivered by native MCP\\n'));\n");git('add','.');git('commit','-m','初始化跨平台桌面验收');
const initial=git('rev-parse','HEAD');
const modelScript=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'../web/tests/native-model.cjs');
let deliveredCalls=null,deliveredCommit=null;
for(const phase of [1,2,3,4]){
 await writeFile(path.join(root,'config.json'),JSON.stringify({phase,node:process.execPath,work,project,platform:process.platform,modelScript,bundledBrowser:true}));
 const child=spawn(binary,['--data-dir',data],{env:{...process.env,AUTO_MONITOR_DESKTOP_ACCEPTANCE:root},stdio:['ignore','pipe','pipe']});let output='';child.stdout.on('data',b=>output+=b);child.stderr.on('data',b=>output+=b);
 const code=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>{child.kill();reject(Error(`Desktop phase ${phase} timed out: ${output}`));},180000);child.on('error',e=>{clearTimeout(timer);reject(e);});child.on('exit',code=>{clearTimeout(timer);resolve(code);});});
 await writeFile(path.join(root,`phase-${phase}.log`),output);
 const receipt=JSON.parse(await readFile(path.join(root,`phase-${phase}.json`),'utf8'));
 if(code!==0||receipt.result.passed!==true)throw Error(JSON.stringify({phase,code,receipt,output}));
 const calls=await readFile(path.join(work,'calls'),'utf8');if(calls!==(phase===1?'one\n':'one\ntwo\n'))throw Error(`Duplicate or missing command execution: ${calls}`);
 const task=JSON.parse(await readFile(path.join(data,'native-tasks/task-1.json'),'utf8'));if(task.task.status!==(phase===1?'Paused':'Succeeded'))throw Error('Persisted command status does not match UI');
 if(phase>=3){
  const workflow=JSON.parse(await readFile(path.join(data,'native-runs/task-2/workflow.json'),'utf8'));
  if(await readFile(path.join(project,'app.txt'),'utf8')!=='delivered by native MCP\n')throw Error('Reviewed code missing from original branch');
  if(git('show','HEAD:app.txt')!=='delivered by native MCP')throw Error('Original branch HEAD does not contain delivery');
  const commit=git('rev-parse','HEAD');if(commit===initial)throw Error('No business commit created');
  const accepted=workflow.deliveries.filter(row=>row.kind==='accepted');
  if(accepted.length!==2||accepted.some(row=>!row.accepted_at||!row.commit))throw Error('Accepted delivery timestamps or commits missing');
  if(phase===3){deliveredCalls=workflow.calls;deliveredCommit=commit;await writeFile(path.join(root,'ai-delivery.json'),JSON.stringify({platform:process.platform,commit,calls:workflow.calls,accepted,at:new Date().toISOString()},null,2));}
  else if(workflow.calls!==deliveredCalls||commit!==deliveredCommit)throw Error('Restart repeated model calls or business commits');
 }
 console.log(`Native ${process.platform} phase ${phase} accepted: ${receipt.result.observed.join(', ')}`);
}
await writeFile(path.join(root,'binary.json'),JSON.stringify({binary,sha256:createHash('sha256').update(await readFile(binary)).digest('hex'),platform:process.platform,at:new Date().toISOString()},null,2));
