// Rehearse the exact native acceptance script against the real HTTP backend.
// This diagnoses shared UI failures locally; GitHub still executes the actual Tauri WebViews.
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,readFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
test('native command and MCP AI UI flows survive four real backend restarts',{timeout:180000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'native-flow-')),work=path.join(root,'work'),project=path.join(root,'project'),data=path.join(root,'data');
 await mkdir(work);await mkdir(project);const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8'}).trim();
 git('init','-b','main');git('config','user.name','原生流程测试');git('config','user.email','native-flow@localhost');await writeFile(path.join(project,'README.md'),'initial\n');await writeFile(path.join(project,'index.html'),"<!doctype html><html><body style=\"margin:0\"><input style=\"position:absolute;left:20px;top:20px;width:240px;height:40px\"><button style=\"position:absolute;left:20px;top:90px;width:240px;height:50px\" onclick=\"document.querySelector('output').textContent='Hello '+document.querySelector('input').value\">Apply</button><output style=\"position:absolute;left:20px;top:180px\">Ready</output></body></html>");await writeFile(path.join(project,'.gitattributes'),'app.txt text eol=lf\n');await mkdir(path.join(project,'tests'),{recursive:true});await writeFile(path.join(project,'tests/delivery.test.cjs'),"const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs');test('delivery',()=>assert.equal(fs.readFileSync('app.txt','utf8'),'delivered by native MCP\\n'));\n");git('add','.');git('commit','-m','初始化原生流程测试');
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(async()=>{await browser.close();await rm(root,{recursive:true,force:true});});
 const script=await readFile('web/tests/desktop-acceptance.js','utf8');let acceptedCalls=null,acceptedCommit=null;
 for(const phase of [1,2,3,4]){
  const backend=spawn(process.env.AUTO_MONITOR_WEB_BIN||'target/debug/auto-monitor-web',['--bind','127.0.0.1:0','--data-dir',data],{stdio:['ignore','pipe','pipe']});let diagnostic='';backend.stderr.on('data',chunk=>diagnostic+=chunk);
  let page;
  try{
   const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(diagnostic)),15000);createInterface({input:backend.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});backend.on('error',reject);});
   page=await browser.newPage();await page.goto(url);await page.waitForFunction(()=>document.querySelector('#create-form [name="worker-provider"]'));
   await page.evaluate(()=>{
    window.__TAURI__={core:{async invoke(command,args={}){
     if(command==='acceptance_report'){window.nativeAcceptanceResult=args.result;return;}
     const url=command==='list_tasks'?'/api/tasks':command==='service_operation'?`/api/service/${args.action}`:`/api/tasks/${args.taskId}/${args.action}`;
     const response=await fetch(url,command==='list_tasks'?{}:{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(args.payload||{})});
     if(!response.ok)throw Error(await response.text());return response.json();
    }}};
   });
   const config={phase,node:process.execPath,work,project,modelScript:path.resolve('web/tests/native-model.cjs'),platform:process.platform};
   await page.evaluate(`(()=>{const config=${JSON.stringify(config)};${script}})()`);
   await page.waitForFunction(()=>window.nativeAcceptanceResult,{},{timeout:120000});
   const result=await page.evaluate(()=>window.nativeAcceptanceResult);assert.equal(result.passed,true,JSON.stringify(result));
   assert.equal(await readFile(path.join(work,'calls'),'utf8'),phase===1?'one\n':'one\ntwo\n');
   if(phase>=3){const workflow=JSON.parse(await readFile(path.join(data,'native-runs/task-2/workflow.json'),'utf8'));const commit=git('rev-parse','HEAD');assert.equal(git('show','HEAD:app.txt'),'delivered by native MCP');assert.equal(workflow.deliveries.filter(row=>row.kind==='accepted').length,2);
    if(phase===3){acceptedCalls=workflow.calls;acceptedCommit=commit;}else{assert.equal(workflow.calls,acceptedCalls);assert.equal(commit,acceptedCommit);}
   }
  }finally{
   await page?.close();if(backend.exitCode===null){const ended=new Promise(resolve=>backend.once('exit',resolve));backend.kill();await ended;}
  }
 }
});
