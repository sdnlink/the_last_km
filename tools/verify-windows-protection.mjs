// Windows-only real CLI/MCP delivery and read-only violation checks.
import {spawnSync} from 'node:child_process';
import {mkdir,readFile,writeFile} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import path from 'node:path';
import assert from 'node:assert/strict';
if(process.platform!=='win32')throw Error('Requires a real Windows runner');
const binary=path.resolve(process.env.AUTO_MONITOR_CLI||'target/release/auto-monitor-cli.exe');
const root=path.resolve('artifacts/windows-file-protection');
await mkdir(root,{recursive:true});
function execute(program,args,expected=0){const result=spawnSync(program,args,{encoding:'utf8',timeout:90000,windowsHide:true,maxBuffer:16*1024*1024});if(result.error)throw result.error;assert.equal(result.status,expected,`${program} ${args.join(' ')}\n${result.stderr}\n${result.stdout}`);return result.stdout;}
const read=async file=>JSON.parse(await readFile(file,'utf8'));
const cases=[];
for(const violation of [false,true]){
 const directory=path.join(root,violation?'readonly-new-file':'protected-delivery');
 const project=path.join(directory,'中文 project'),data=path.join(directory,'data');await mkdir(project,{recursive:true});
 const git=(...args)=>execute('git',['-C',project,...args]).trim();
 git('init','-b','main');git('config','user.name','Windows 文件保护验收');git('config','user.email','native@localhost');
 await writeFile(path.join(project,'README.md'),'original\n');await writeFile(path.join(project,'.gitattributes'),'app.txt text eol=lf\nREADME.md text eol=lf\n');git('add','.');git('commit','-m','初始化 Windows 文件保护验收');
 const initialHead=git('rev-parse','HEAD');
 async function request(action,payload,task){const file=path.join(directory,`request-${action}.json`);await writeFile(file,JSON.stringify(payload));return JSON.parse(execute(binary,['tasks',action,'--data-dir',data,'--file',file,...(task?['--task',task]:[])]));}
 async function mcp(payload){const file=path.join(directory,'request-mcp.json');await writeFile(file,JSON.stringify(payload));return JSON.parse(execute(binary,['mcp','--data-dir',data,'--file',file]));}
 const settings=await mcp({action:'mcp-settings'});
 await mcp({action:'mcp-save',id:'native-protection',revision:settings.new_revision,profile:{transport:'stdio',program:process.execPath,args:[path.resolve('web/tests/native-model.cjs')],cwd:project}});
 const role={provider:'mcp',model:'native-acceptance-model',mcp:{server:'native-protection',tool:'develop',arguments:{prompt:'{prompt}',context:'{context}',model:'{model}',read_only:'{read_only}'}}};
 const task=await request('create',{name:'Windows 保护与交付',agent:{requirement:violation?'probe-readonly-new-file':'probe-protected-file',cwd:project,worker:role,reviewer:role,...(violation?{}:{referee:role}),protected_paths:['./readme.MD'],auto_merge:true,max_agent_calls:10,max_runtime_seconds:600,checks:{'check:1':'Node app.txt content assertion'}}});
 execute(binary,['tasks','run','--data-dir',data,'--task',task.id],violation?1:0);
 const run=path.join(data,'native-runs',task.id),workflow=await read(path.join(run,'workflow.json'));
 const receipt=await read(path.join(run,'turns','000004','execution.json'));
 assert.equal(receipt.filesystem.mechanism,'windows_shared_handles');assert.equal(receipt.filesystem.full_write_boundary,false);assert.equal(receipt.filesystem.source_read_only,true);assert.ok(receipt.filesystem.protected_entries>0);
 assert.equal(receipt.filesystem.candidate_unchanged,!violation);
 assert.equal(await readFile(path.join(project,'README.md'),'utf8'),'original\n');
 const accepted=workflow.deliveries.filter(row=>row.kind==='accepted');
 if(violation){assert.equal(workflow.calls,4);assert.equal(accepted.length,0);assert.equal(git('rev-parse','HEAD'),initialHead);assert.ok(workflow.last_error.includes('只读角色修改了候选文件'));assert.equal(await readFile(path.join(workflow.workspace,'unexpected-reviewer-file.txt'),'utf8'),'must not be accepted');}
 else{assert.equal(workflow.calls,6);assert.equal(accepted.length,2);assert.equal(git('show','HEAD:app.txt'),'delivered by native MCP');}
 cases.push({name:violation?'readonly_new_file_rejected':'protected_delivery',passed:true,calls:workflow.calls,accepted:accepted.length,filesystem:receipt.filesystem});
}
const result={passed:true,platform:process.platform,binary_sha256:createHash('sha256').update(await readFile(binary)).digest('hex'),at:new Date().toISOString(),cases};
await writeFile(path.join(root,'protection.json'),JSON.stringify(result,null,2));console.log(JSON.stringify(result));
