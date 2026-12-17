// Real two-repository evolution, regression failure and interrupted publication on each platform.
import {spawnSync} from 'node:child_process';
import {mkdir,readFile,writeFile,unlink,access} from 'node:fs/promises';
import path from 'node:path';
import assert from 'node:assert/strict';
const root=path.resolve(process.env.AUTO_MONITOR_MULTI_EVOLUTION_ROOT||'artifacts/native-multi-evolution');
const main=path.join(root,'main'),api=path.join(root,'api'),data=path.join(root,'data');
const binary=path.resolve(process.env.AUTO_MONITOR_CLI_BIN||`target/release/auto-monitor-cli${process.platform==='win32'?'.exe':''}`);
const execute=(program,args,expected=0)=>{const result=spawnSync(program,args,{encoding:'utf8',windowsHide:true,timeout:120000,maxBuffer:16*1024*1024});if(result.error)throw result.error;assert.equal(result.status,expected,`${program}: ${result.stderr}\n${result.stdout}`);return result.stdout;};
const git=(directory,...args)=>execute('git',['-C',directory,...args]).trim();
const exists=file=>access(file).then(()=>true,()=>false);
for(const [directory,branch] of [[main,'main'],[api,'master']]){await mkdir(directory,{recursive:true});git(directory,'init','-b',branch);git(directory,'config','user.name','多仓库独立演进');git(directory,'config','user.email','test@localhost');await writeFile(path.join(directory,'README.md'),'original\n');await writeFile(path.join(directory,'.gitattributes'),'app.txt text eol=lf\n');git(directory,'add','.');git(directory,'commit','-m','准备原分支');}
const before={main:git(main,'rev-parse','HEAD'),api:git(api,'rev-parse','HEAD')};
const check=path.join(root,'check.cjs');
await writeFile(check,`const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const root=${JSON.stringify(root)},sources=JSON.parse(process.env.AUTO_MONITOR_REPOSITORIES),repository=process.env.AUTO_MONITOR_REPOSITORY;
assert.equal(Object.keys(sources).length,2);assert.equal(path.resolve(process.cwd()).toLowerCase(),path.resolve(sources[repository]).toLowerCase());
assert.notEqual(sources.main,${JSON.stringify(main)});assert.notEqual(sources.api,${JSON.stringify(api)});
const candidate=fs.existsSync(path.join(sources.api,'app.txt')),cache=process.env.CARGO_TARGET_DIR;
if(candidate){for(const directory of Object.values(sources))assert.equal(fs.readFileSync(path.join(directory,'app.txt'),'utf8'),'delivered by native MCP\\n');assert.equal(fs.readFileSync(path.join(cache,'dependency'),'utf8'),repository);}
fs.writeFileSync(path.join(cache,'dependency'),repository);fs.appendFileSync(path.join(root,'checks.jsonl'),JSON.stringify({candidate,repository,sources,cache})+'\\n');
if(candidate&&repository==='api'){
 assert.ok(fs.existsSync(path.join(root,'environment-ready')),'API independent regression failed');
 if(!fs.existsSync(path.join(root,'lock-prepared'))){fs.writeFileSync(${JSON.stringify(path.join(main,'.git/index.lock'))},'interrupted main index operation');fs.writeFileSync(path.join(root,'lock-prepared'),'ready');}
}
`);
const role={provider:'mcp',model:'native-acceptance-model',mcp:{server:'multi-evolution',tool:'develop',arguments:{prompt:'{prompt}',context:'{context}',model:'{model}',read_only:'{read_only}'}}};
const input=path.join(root,'input.json');await writeFile(input,JSON.stringify({name:'多仓库独立演进',agent:{requirement:'multi-evolution：API 与客户端交付后独立验证并分别合回原分支',cwd:main,repositories:{api},worker:role,reviewer:role,referee:role,auto_merge:true,max_agent_calls:30,max_runtime_seconds:600,checks:{'check:1':'Node app.txt content assertion'}},verification:{checks:['main','api'].map(repository=>({id:repository+'-regression',repository,program:process.execPath,args:[check],timeout_seconds:15}))}}));
const settings=path.join(root,'mcp.json');await writeFile(settings,JSON.stringify({action:'mcp-settings'}));const initial=JSON.parse(execute(binary,['mcp','--data-dir',data,'--file',settings]));
await writeFile(settings,JSON.stringify({action:'mcp-save',id:'multi-evolution',revision:initial.new_revision,profile:{transport:'stdio',program:process.execPath,args:[path.resolve('web/tests/native-model.cjs')],cwd:main,environment:{}}}));execute(binary,['mcp','--data-dir',data,'--file',settings]);
const evolve=expected=>JSON.parse(execute(binary,['evolve','--data-dir',data,'--file',input],expected));
const rejected=evolve(1);assert.equal(rejected.calls,24);assert.equal(rejected.current.candidate.passed,false);for(const [name,directory]of Object.entries({main,api}))assert.equal(git(directory,'rev-parse','HEAD'),before[name]);
const originalLog=rejected.current.candidate.results[1].stderr,originalBytes=await readFile(originalLog);
await writeFile(path.join(root,'environment-ready'),'ready');
const partial=evolve(1);assert.equal(partial.calls,24);assert.equal(partial.current.candidate.passed,true);assert.equal(partial.current.promotion.repositories.api.status,'merged');assert.equal(partial.current.promotion.repositories.main.status,'prepared');
const apiCommit=git(api,'rev-parse','HEAD');assert.notEqual(apiCommit,before.api);assert.equal(git(main,'rev-parse','HEAD'),before.main);assert.equal(await exists(path.join(main,'app.txt')),false);
await unlink(path.join(main,'.git/index.lock'));
const completed=evolve(0);assert.equal(completed.calls,24);assert.equal(completed.status,'completed');assert.equal(git(api,'rev-parse','HEAD'),apiCommit);assert.deepEqual(await readFile(originalLog),originalBytes);
const commits={main:git(main,'rev-parse','HEAD'),api:apiCommit};
for(const [name,directory]of Object.entries({main,api})){assert.equal(completed.history[0].verification.promotion.repositories[name].status,'merged');assert.equal(await readFile(path.join(directory,'app.txt'),'utf8'),'delivered by native MCP\n');assert.ok(!git(directory,'worktree','list','--porcelain').includes('auto-monitor-shared'));}
assert.equal(completed.history[0].verification.cleanup.removed,true);assert.equal(evolve(0).calls,24);assert.equal(git(main,'rev-parse','HEAD'),commits.main);
const checks=(await readFile(path.join(root,'checks.jsonl'),'utf8')).trim().split('\n').map(JSON.parse);assert.equal(checks.length,6,'baseline two checks; candidate failure two; candidate retry two; promotion resume must not recheck');assert.equal(new Set(checks.map(row=>row.cache)).size,2);
const receipt={passed:true,platform:process.platform,calls:completed.calls,commits,independent_checks:checks.length,partial_merge_recovered:true,models_repeated:false,original_failure_retained:true,workspaces_removed:true};await writeFile(path.join(root,'receipt.json'),JSON.stringify(receipt,null,2));console.log(JSON.stringify(receipt));
