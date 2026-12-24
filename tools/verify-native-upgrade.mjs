// Exercise persisted business data with two real release executables, never synthetic checkpoints.
import {spawnSync} from 'node:child_process';
import {mkdir,readFile,writeFile,chmod,readdir} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {contentCheckCommand} from './native-upgrade-command.mjs';
const projectRoot=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const values=new Map();for(let i=2;i<process.argv.length;i+=2){const key=process.argv[i],value=process.argv[i+1];if(!['--baseline-cli','--candidate-cli','--root','--phase'].includes(key)||!value||values.has(key))throw Error('Invalid upgrade test arguments');values.set(key,value);}
const phase=values.get('--phase')||'all';assert.ok(['all','prepare','resume'].includes(phase));
const root=path.resolve(values.get('--root')||'artifacts/native-upgrade');
const baseline=path.resolve(values.get('--baseline-cli')||`artifacts/upgrade-baseline/auto-monitor-cli${process.platform==='win32'?'.exe':''}`);
const candidate=path.resolve(values.get('--candidate-cli')||`target/release/auto-monitor-cli${process.platform==='win32'?'.exe':''}`);
const lock=JSON.parse(await readFile(path.join(projectRoot,'tools/upgrade-baseline.json'),'utf8'));
const data=path.join(root,'data'),project=path.join(root,'project');await mkdir(root,{recursive:true});
function execute(binary,args,expected=0){const result=spawnSync(binary,args,{encoding:'utf8',timeout:90000,windowsHide:true,maxBuffer:16*1024*1024});if(result.error)throw result.error;if(result.status!==expected)throw Error(`${binary} ${args.slice(0,2).join(' ')} exited ${result.status}: ${result.stderr}\n${result.stdout}`);return result.stdout;}
async function command(binary,action,payload,task){const args=['tasks',action,'--data-dir',data];if(task)args.push('--task',task);if(payload!==undefined){const file=path.join(root,`request-${action}.json`);await writeFile(file,JSON.stringify(payload));args.push('--file',file);}return JSON.parse(execute(binary,args));}
async function service(binary,payload){const file=path.join(root,'request-mcp.json');await writeFile(file,JSON.stringify(payload));return JSON.parse(execute(binary,['mcp','--data-dir',data,'--file',file]));}
const hash=bytes=>createHash('sha256').update(bytes).digest('hex');
const read=async file=>JSON.parse(await readFile(file,'utf8'));
const workflow=id=>path.join(data,'native-runs',id,'workflow.json');
const git=(...args)=>execute('git',['-C',project,...args]).trim();
async function evidence(id){const turns=path.join(data,'native-runs',id,'turns');const result={};for(const turn of await readdir(turns)){for(const name of ['context.json','report.json','stdout.log','stderr.log','execution.json']){const file=path.join(turns,turn,name);result[path.relative(root,file)]=hash(await readFile(file));}}return result;}
async function assertPreserved(files){for(const [file,digest] of Object.entries(files))assert.equal(hash(await readFile(path.join(root,file))),digest,`Original evidence modified: ${file}`);}
if(phase!=='resume'){
 if(process.platform!=='win32')await chmod(baseline,0o755);
 assert.equal(execute(baseline,['--version']).trim(),`auto-monitor-cli ${lock.version}`);
 await mkdir(project,{recursive:true});git('init','-b','main');git('config','user.name','跨版本升级验收');git('config','user.email','upgrade@localhost');await writeFile(path.join(project,'README.md'),'initial\n');await writeFile(path.join(project,'.gitattributes'),'app.txt text eol=lf\n');
 await mkdir(path.join(project,'tests'));
 await writeFile(path.join(project,'tests/delivery.test.cjs'),"require('node:assert/strict').equal(require('node:fs').readFileSync('app.txt','utf8'),'delivered by native MCP\\n');\n");
 git('add','.');git('commit','-m','初始化升级验收仓库');
 const commandWork=path.join(root,'command-work');await mkdir(commandWork,{recursive:true});
 const commandTask=await command(baseline,'create',{name:'旧版命令交付',modules:[{name:'持久日志',program:process.execPath,cwd:commandWork,args:['-e',"require('fs').appendFileSync('command-count','one\\n');console.log('旧版执行日志')"]}]});
 execute(baseline,['tasks','run','--data-dir',data,'--task',commandTask.id]);
 const initial=await service(baseline,{action:'mcp-settings'});
 await service(baseline,{action:'mcp-save',id:'upgrade-model',revision:initial.new_revision,profile:{transport:'stdio',program:process.execPath,args:[path.join(projectRoot,'web/tests/native-model.cjs')],cwd:project,environment:{UPGRADE_TEST_CREDENTIAL:'synthetic-upgrade-private-value'}}});
 const role={provider:'mcp',model:'native-acceptance-model',mcp:{server:'upgrade-model',tool:'develop',arguments:{prompt:'{prompt}',context:'{context}',model:'{model}',read_only:'{read_only}'}}};
 const contentCommand=contentCheckCommand(process.execPath);
 const task=await command(baseline,'create',{name:'跨版本 AI 交付',agent:{requirement:'交付 app.txt 并独立审查，升级继续原候选',cwd:project,worker:role,reviewer:role,referee:role,auto_merge:true,max_agent_calls:4,max_runtime_seconds:3600,checks:{'check:1':contentCommand}}});
 execute(baseline,['tasks','run','--data-dir',data,'--task',task.id],1);
 const before=await read(workflow(task.id));assert.equal(before.calls,4);assert.equal(before.active_since,null);assert.ok(before.deliveries.some(row=>row.kind==='accepted'&&row.task_id==='BUILD'&&row.merged));
 assert.equal(git('show','HEAD:app.txt'),'delivered by native MCP');
 const record=before.deliveries.find(row=>row.kind==='accepted'&&row.task_id==='BUILD');
 const snapshot={version:lock.version,baseline_sha256:hash(await readFile(baseline)),baseline_commit:lock.commit,task_id:task.id,command_id:commandTask.id,
  calls:before.calls,elapsed_seconds:before.elapsed_seconds,record,source_commit:git('rev-parse','HEAD'),evidence:await evidence(task.id),settings_sha256:hash(await readFile(path.join(data,'mcp-settings.json'))),at:new Date().toISOString()};
 await writeFile(path.join(root,'before.json'),JSON.stringify(snapshot,null,2));
 console.log(`Prepared real ${lock.version} data: ${task.id}, 4 calls, BUILD accepted and merged`);
}
if(phase!=='prepare'){
 const before=await read(path.join(root,'before.json'));
 const actualVersion=execute(candidate,['--version']).trim().split(' ').at(-1);assert.notEqual(actualVersion,before.version,'Upgrade requires distinct real application versions');
 const snapshot=await command(candidate,'list');const task=snapshot.find(row=>row.id===before.task_id);assert.ok(task);assert.equal(task.workflow.calls,before.calls);assert.ok(task.workflow.accepted.includes('BUILD'));
 await assertPreserved(before.evidence);assert.equal(hash(await readFile(path.join(data,'mcp-settings.json'))),before.settings_sha256);
 const commandHistory=snapshot.find(row=>row.id===before.command_id);assert.equal(commandHistory.status,'Succeeded');
 // Read logs through the same CLI interface with an explicit module ID.
 const logs=JSON.parse(execute(candidate,['tasks','logs','--data-dir',data,'--task',before.command_id,'--module','module-1']));assert.ok(Buffer.from(logs.stdout).toString('utf8').includes('旧版执行日志'));
 await command(candidate,'budget',{max_agent_calls:30},before.task_id);
 // The old plan has no stage approvals: observe the refusal before requesting a public replan.
 execute(candidate,['tasks','run','--data-dir',data,'--task',before.task_id],1);
 const blocked=(await command(candidate,'list')).find(row=>row.id===before.task_id);
 assert.equal(blocked.workflow.calls,before.calls,'Legacy refusal must not invoke a model');
 assert.ok(blocked.workflow.recovery_replan_revision);
 await assertPreserved(before.evidence);
 await command(candidate,'replan-recovery',{revision:blocked.workflow.recovery_replan_revision,request:'保留旧版 BUILD 交付、候选和历史证据，为当前代码输入补齐四份独立准备派单、BUILD-CHECK 实施核对和最终 VERIFY；不得重跑旧 BUILD，不改原交付文本。'},before.task_id);
 execute(candidate,['tasks','run','--data-dir',data,'--task',before.task_id]);
 const after=await read(workflow(before.task_id));assert.equal(after.calls,before.calls+19,'Upgrade freezes the spec, reviews both details and four preparations, checks implementation and verifies once');assert.ok(after.elapsed_seconds>=before.elapsed_seconds);
 const accepted=after.deliveries.filter(row=>row.kind==='accepted');assert.equal(accepted.length,7);const original=accepted.find(row=>row.task_id==='BUILD');assert.equal(original.commit,before.record.commit);assert.equal(original.accepted_at,before.record.accepted_at);
 assert.equal(git('merge-base',before.source_commit,'HEAD'),before.source_commit,'Upgrade preserves the old accepted business commit');
 assert.equal(git('show','HEAD:app.txt'),'delivered by native MCP');
 assert.equal((await readFile(path.join(root,'command-work','command-count'),'utf8')),'one\n','Opening upgraded data must not repeat old commands');
 await assertPreserved(before.evidence);
 const manifest=await command(candidate,'delivery-manifest',undefined,before.task_id);assert.ok(manifest);
 const final=await command(candidate,'list');assert.equal(final.find(row=>row.id===before.task_id).status,'Succeeded');
 const receipt={passed:true,platform:process.platform,from:before.version,to:actualVersion,baseline_commit:before.baseline_commit,baseline_sha256:before.baseline_sha256,candidate_sha256:hash(await readFile(candidate)),calls_before:before.calls,calls_after:after.calls,
  elapsed_before:before.elapsed_seconds,elapsed_after:after.elapsed_seconds,accepted,source_commit:before.source_commit,evidence_files:Object.keys(before.evidence).length,command_executions:1,at:new Date().toISOString()};
 await writeFile(path.join(root,'upgrade.json'),JSON.stringify(receipt,null,2));console.log(JSON.stringify({passed:true,platform:receipt.platform,from:receipt.from,to:receipt.to,calls:[receipt.calls_before,receipt.calls_after],evidence_files:receipt.evidence_files}));
}
