// Real native web process replacement, failed startup, source rollback and saved-operation recovery.
import {spawn,spawnSync} from 'node:child_process';
import {mkdir,readFile,writeFile,copyFile,chmod,unlink} from 'node:fs/promises';
import path from 'node:path';
import net from 'node:net';
import assert from 'node:assert/strict';
const root=path.resolve(process.env.AUTO_MONITOR_SERVICE_UPGRADE_ROOT||'artifacts/native-service-upgrade');
const desktop=process.env.AUTO_MONITOR_UPGRADE_KIND==='desktop';
const suffix=process.platform==='win32'?'.exe':'';
const sourceCli=path.resolve(process.env.AUTO_MONITOR_CLI_BIN||`target/release/auto-monitor-cli${suffix}`);
const sourceWeb=path.resolve(desktop?(process.env.AUTO_MONITOR_DESKTOP_BIN||`target/debug/auto-monitor-desktop${suffix}`):(process.env.AUTO_MONITOR_WEB_BIN||`target/release/auto-monitor-web${suffix}`));
await mkdir(path.join(root,'tools'),{recursive:true});
const cli=path.join(root,'tools','auto-monitor-cli'+suffix),web=path.join(root,'tools','auto-monitor-web'+suffix);
for(const [source,destination] of [[sourceCli,cli],[sourceWeb,web]]){await copyFile(source,destination);await chmod(destination,0o755);}
const execute=(program,args,expected=0)=>{const result=spawnSync(program,args,{encoding:'utf8',windowsHide:true,timeout:120000,maxBuffer:16*1024*1024});if(result.error)throw result.error;assert.equal(result.status,expected,`${program}: ${result.stderr}\n${result.stdout}`);return result.stdout;};
const git=(directory,...args)=>execute('git',['-C',directory,...args]).trim();
const json=async file=>JSON.parse(await readFile(file,'utf8'));
const wait=async (test,seconds=30)=>{const until=Date.now()+seconds*1000;while(Date.now()<until){const value=await test().catch(()=>null);if(value)return value;await new Promise(r=>setTimeout(r,100));}throw Error('Timed out waiting for native service');};
const health=async address=>{const r=await fetch(`http://${address}/api/health`,{signal:AbortSignal.timeout(1000),headers:{connection:'close'}});assert.equal(r.status,200);return r.json();};
const port=()=>new Promise((resolve,reject)=>{const socket=net.createServer();socket.on('error',reject);socket.listen(0,'127.0.0.1',()=>{const p=socket.address().port;socket.close(()=>resolve(p));});});
const receipts=[];
for(const scenario of ['ready','rollback','concurrent','interrupted']) {
 const work=path.join(root,scenario),project=path.join(work,'source'),data=path.join(work,'evolution-data'),serviceData=path.join(work,'service-data'),guardian=path.join(work,'guardian'),installed=path.join(work,'native-service'+suffix);
 await mkdir(project,{recursive:true});git(project,'init','-b','main');git(project,'config','user.name','原生服务升级验收');git(project,'config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'baseline\n');await writeFile(path.join(project,'.gitignore'),'out/\n');await writeFile(path.join(project,'.gitattributes'),'app.txt text eol=lf\n');git(project,'add','.');git(project,'commit','-m','准备服务升级基线');
 const base=git(project,'rev-parse','HEAD'),baseTree=git(project,'rev-parse','HEAD^{tree}');
 await copyFile(web,installed);await chmod(installed,0o755);const previous=await readFile(installed);
 const address=`127.0.0.1:${await port()}`;
 const acceptance=path.join(work,'desktop-acceptance'),commandWork=path.join(work,'command-work');
 if(desktop){
  await mkdir(commandWork,{recursive:true});await mkdir(acceptance,{recursive:true});await writeFile(path.join(acceptance,'config.json'),JSON.stringify({mode:'upgrade'}));
  const taskInput=path.join(work,'task.json');await writeFile(taskInput,JSON.stringify({name:'升级前保存的任务',modules:[{name:'原生命令',program:process.execPath,args:['-e',"require('fs').appendFileSync('command-calls','one\\n');console.log('desktop-upgrade-command')"],cwd:commandWork}]}));
  execute(cli,['tasks','create','--data-dir',serviceData,'--file',taskInput]);
 }
 const guard=spawn(cli,['guard','--state-dir',guardian,'--stop-timeout-ms','10000','--',installed,...(desktop?['--health-bind',address]:['--bind',address]),'--data-dir',serviceData,'--resume-interrupted'],{stdio:['ignore','pipe','pipe'],windowsHide:true,env:{...process.env,...(desktop?{AUTO_MONITOR_DESKTOP_ACCEPTANCE:acceptance}:{})}});
 let evolutionChild;let output='';guard.stdout.on('data',b=>output+=b);guard.stderr.on('data',b=>output+=b);let exited=false;guard.on('exit',()=>exited=true);
 try {
 const initial=await wait(()=>health(address),90);assert.ok(initial.instance);assert.ok(initial.pid);
 let savedTask;
 if(desktop){const report=await wait(()=>json(path.join(acceptance,`window-${initial.pid}.json`)),60);assert.equal(report.result.passed,true);savedTask={id:report.result.task_id};}
 else {
 const savedResponse=await fetch(`http://${address}/api/tasks`,{method:'POST',headers:{origin:`http://${address}`,'content-type':'application/json',connection:'close'},body:JSON.stringify({name:'升级前保存的任务',modules:[{name:'原生命令',program:cli,args:['--help'],cwd:project}]})});assert.equal(savedResponse.status,201);savedTask=await savedResponse.json();
 }
 const role={provider:'mcp',model:'native-acceptance-model',mcp:{server:'service-evolution',tool:'develop',arguments:{prompt:'{prompt}',context:'{context}',model:'{model}',read_only:'{read_only}'}}};
 const check=path.join(work,'check.cjs');await writeFile(check,`const fs=require('node:fs');if(fs.existsSync('app.txt')){require('node:assert/strict').equal(fs.readFileSync('app.txt','utf8'),'delivered by native MCP\\n');${scenario==='concurrent'?`fs.writeFileSync(${JSON.stringify(path.join(project,'user-work.txt'))},'concurrent user work');`:''}}`);
 const input=path.join(work,'input.json');await writeFile(input,JSON.stringify({name:'service-evolution',agent:{requirement:'service-evolution：交付原生产物，并独立验证后替换本机服务',cwd:project,worker:role,reviewer:role,referee:role,auto_merge:true,max_agent_calls:30,max_runtime_seconds:600,checks:{'check:1':'Node app.txt content assertion'}},verification:{checks:[{id:'full-regression',program:process.execPath,args:[check],timeout_seconds:10}]},activation:{guardian_dir:guardian,destination:installed,artifact:'out/native-service'+suffix,health_address:address,timeout_seconds:desktop?45:2}}));
 const settings=path.join(work,'mcp.json');await writeFile(settings,JSON.stringify({action:'mcp-settings'}));const config=JSON.parse(execute(cli,['mcp','--data-dir',data,'--file',settings]));await writeFile(settings,JSON.stringify({action:'mcp-save',id:'service-evolution',revision:config.new_revision,profile:{transport:'stdio',program:process.execPath,args:[path.resolve('web/tests/native-model.cjs')],cwd:project,environment:{AUTO_MONITOR_ACCEPTANCE_SERVICE:scenario==='ready'||scenario==='interrupted'?web:cli}}}));execute(cli,['mcp','--data-dir',data,'--file',settings]);
 const evolve=(expected=0)=>JSON.parse(execute(cli,['evolve','--data-dir',data,'--file',input],expected));
 let result;
 if(scenario==='interrupted') {
   // Interrupt only the external caller after Guardian has durably accepted the operation.
   const child=evolutionChild=spawn(cli,['evolve','--data-dir',data,'--file',input],{stdio:['ignore','pipe','pipe'],windowsHide:true});let childError='';child.stderr.on('data',b=>childError+=b);child.stdout.resume();
   await wait(async()=>{const pointer=await json(path.join(guardian,'guardian-upgrade.json'));const record=await json(path.join(guardian,'upgrades',pointer.id+'.json'));return record;},120);
   const closed=new Promise(resolve=>child.once('close',resolve));assert.equal(child.kill('SIGKILL'),true);await closed;
   await wait(async()=>{const pointer=await json(path.join(guardian,'guardian-upgrade.json'));return (await json(path.join(guardian,'upgrades',pointer.id+'.json'))).phase==='ready';},120);
   result=evolve();assert.equal(result.status,'completed',childError);
 } else if(scenario==='concurrent') {
   // A genuine untracked user file blocks promotion, before service replacement.
   const waiting=evolve(1);assert.equal(waiting.status,'waiting');assert.equal(git(project,'rev-parse','HEAD'),base);assert.deepEqual(await readFile(installed),previous);assert.equal((await health(address)).pid,initial.pid);
   await unlink(path.join(project,'user-work.txt')); // The check receipt is reused; it must not write the user file again.
   result=evolve(1);assert.equal(result.status,'rolled_back');
 } else result=evolve(scenario==='ready'?0:1);
 const calls=result.calls;assert.equal(calls,14);
 const after=await wait(()=>health(address));assert.notEqual(after.pid,initial.pid);assert.notEqual(after.instance,initial.instance);
 if(scenario==='ready'||scenario==='interrupted') {assert.equal(result.status,'completed');assert.deepEqual(await readFile(installed),await readFile(web));assert.notEqual(git(project,'rev-parse','HEAD'),base);assert.equal(result.history[0].verification.activation.phase,'ready');}
 else {assert.equal(result.status,'rolled_back');assert.deepEqual(await readFile(installed),previous);assert.equal(git(project,'rev-parse','HEAD^{tree}'),baseTree);const rollback=result.current.source_rollback.main.commit;const candidate=result.current.promotion.repositories.main.candidate;assert.equal(git(project,'rev-list','--parents','-n','1',rollback),`${rollback} ${candidate}`);assert.equal(result.current.activation.phase,'rolled_back');assert.ok(result.current.activation.failure);const startup=result.current.activation.diagnostics.find(row=>row.phase==='probing');assert.ok((await readFile(startup.stderr,'utf8')).length>0);assert.equal(result.current.activation.startup_exit.code,2);}
 const head=git(project,'rev-parse','HEAD');const repeat=evolve(result.status==='completed'?0:1);assert.equal(repeat.calls,calls);assert.equal(git(project,'rev-parse','HEAD'),head);assert.equal((await health(address)).pid,after.pid);
 if(desktop){
  const report=await wait(()=>json(path.join(acceptance,`window-${after.pid}.json`)),60);assert.equal(report.result.passed,true);assert.ok(report.result.tasks.some(row=>row.id===savedTask.id&&row.status==='Succeeded'));assert.equal(await readFile(path.join(commandWork,'command-calls'),'utf8'),'one\n');
  const exit=await json(path.join(guardian,'child-exit.json'));assert.equal(exit.action,'restart');assert.equal(exit.saved,true);assert.equal(exit.pid,initial.pid);
 }else {
 const persisted=await fetch(`http://${address}/api/tasks`,{headers:{connection:'close'}}).then(r=>r.json());assert.ok(persisted.some(row=>row.id===savedTask.id&&row.name==='升级前保存的任务'),'original console data survives replacement');
 }
 const state=await json(path.join(guardian,'guardian.json'));assert.equal(state.restarts,0,'planned activation does not spend crash-restart budget');
 receipts.push({scenario,passed:true,calls,phase:result.status,original_pid:initial.pid,current_pid:after.pid,repeated_restart:false,source_history_preserved:true,console_data_preserved:true,webview_verified:desktop});
 } catch(error) {throw Error(`${scenario}: ${error.stack}\nGuardian output:\n${output}`);}
 finally {if(evolutionChild&&evolutionChild.exitCode===null&&evolutionChild.signalCode===null)evolutionChild.kill('SIGKILL');await writeFile(path.join(guardian,'guardian-control.json'),JSON.stringify({action:'stop'})).catch(()=>{});await wait(async()=>exited).catch(()=>guard.kill('SIGKILL'));}
}
await writeFile(path.join(root,'receipt.json'),JSON.stringify({passed:true,platform:process.platform,kind:desktop?'desktop':'web',scenarios:receipts},null,2));console.log(JSON.stringify(receipts));
