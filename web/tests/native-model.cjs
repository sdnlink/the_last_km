// Controlled MCP agent for native acceptance; never packaged in the application.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const readline = require('node:readline');
const development = require('./development-model.cjs');
const contents = 'delivered by native MCP\n';
function contract(id, verification) {
  return {id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'交付可读取的 app.txt 并独立验证',inputs:'原始需求',outputs:'已验证的交付文件',
    boundaries:['仅修改 app.txt'],verification:['Given 原始需求 | When 开发并验证 | Then app.txt 内容正确'],depends_on:verification?['BUILD']:[],
    delivery_scope:verification?'requirement':'function',criterion_ids:verification?['main:1','req:1:1']:['main:1'],check_ids:['check:1'],test_files:[],
    edit_files:verification?[]:['app.txt'],dispatch_requirements:verification?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,
    ...(verification?{kind:'verification',publication_source_task:null}:{})};
}
function agent(args) {
  const context=args.context;
  const requirement=context.requirement||'';
  const structured=context.development_kind==='feature' || Array.isArray(context.workflow_contract?.requirements);
  const windows=process.platform==='win32';
  const windowsScript=windows&&context.acceptance_script_shell==='powershell';
  const registeredWindowsCheck=windows&&!windowsScript;
  const acceptanceCheck=structured?(registeredWindowsCheck?'check:2':'A-1'):'check:1';
  assert.ok(args.prompt.includes('本轮输入：'));
  assert.ok(Array.isArray(context.skills));
  assert.equal(args.model,'native-acceptance-model');
  if(requirement.includes('fault-led-evolution')) {
    const selection=context.receipts['/evolution/selection'];
    assert.equal(selection.issue.kind,'Cannot resume checkpoint');
    assert.ok(selection.source_heads.main);
    assert.equal(JSON.stringify(selection).includes('controlled-evidence-secret'),false);
    const {createHash}=require('node:crypto');
    for(const evidence of selection.issue.evidence)assert.equal(createHash('sha256').update(fs.readFileSync(evidence.path)).digest('hex'),evidence.sha256);
  }
  const result=context.report_template;
  if(result.action==='submit_detail') {
    for(const detail of Object.values(result.design_details)) {
      for(const key of ['input','expected_output','solution','verification','conclusion']) {
        if(key in detail)detail[key]='复用已交付 app.txt，补齐 delivery.cjs 四阶段并以内容断言验证，保留历史提交';
      }
      if('files_touched' in detail)detail.files_touched={main:['delivery.cjs','app.txt']};
    }
    return result;
  }
  if(result.action==='accept_detail') {
    for(const review of Object.values(result.design_reviews)) {
      review.verdict='accept';review.evidence='逐条核对原详设、文件范围、已交付内容及原生内容断言';
    }
    return result;
  }
  const staged=context.development_sequence?.required===true;
  if(staged && development.preparationTurn(context,result))return result;
  const multiple=requirement.includes('multi-evolution');
  const service=requirement.includes('service-evolution');
  const target=path.join(context.workspace,'app.txt');
  const upgrading = staged && context.accepted?.includes('BUILD');
  if(context.stage==='plan'&&(structured || upgrading)) {
    assert.equal(args.read_only,true);
    const quote=value=>"'"+value.replaceAll("'","'\\''")+"'";
    const assertion=`const fs=require('node:fs'),assert=require('node:assert/strict');assert.equal(fs.existsSync('app.txt')?fs.readFileSync('app.txt','utf8'):null,${JSON.stringify(contents)},'native-content-mismatch');`;
    if(windowsScript){
      result.acceptance_tests=[{id:'A-1',shell:'powershell',source:[
        "$ErrorActionPreference = 'Stop'",
        "$target = Join-Path (Get-Location) 'app.txt'",
        "if (!(Test-Path -LiteralPath $target -PathType Leaf) -or ([IO.File]::ReadAllText($target) -cne ('delivered by native MCP' + [char]10))) {",
        "  [Console]::Error.WriteLine('native-content-mismatch'); exit 7",
        "}",
        "exit 0",
      ].join('\n')}];
    }else if(!windows)result.acceptance_tests=[{id:'A-1',source:`${quote(process.execPath)} -e ${quote(assertion)}\n`}];
    const baselineCheck = registeredWindowsCheck ? 'check:1' : 'A-1:syntax';
    const contentCheck = registeredWindowsCheck ? 'check:2' : 'A-1';
    if(upgrading && registeredWindowsCheck) {
      result.execution_configuration={version:1,checks:{
        'check:2':context.checks['check:1']
      }};
    }
    result.spec=['main:1','req:1:1'].map((criterion_id,index)=>({
      id:`R${index+1}`,criterion_id,requirement:'交付 app.txt 并保留可执行的内容验收',
      acceptance:'读取 app.txt，内容逐字等于 delivered by native MCP 加换行',check_ids:[contentCheck],
      precheck_ids:[baselineCheck],
      red_checks:upgrading?[]:[{check_id:contentCheck,failure_marker:registeredWindowsCheck?'ENOENT':'native-content-mismatch'}],
      ...(upgrading?{green_checks:[contentCheck]}:{}),
      ...(registeredWindowsCheck&&!upgrading?{acceptance_paths:['tests/delivery.test.cjs']}:{})
    }));
    result.summary='冻结内容需求与先红后绿验收，交 Worker 拆解';
  } else if(context.stage==='plan'||context.stage==='plan_assignments') {
    assert.equal(args.read_only,true);
    result.plan=[contract('BUILD',false),contract('VERIFY',true)];
    if(multiple){const api=contract('API',false);api.repository='api';result.plan[0].depends_on=['API'];result.plan.unshift(api);}
    if(service)result.plan[0].edit_files.push('out/native-service'+(process.platform==='win32'?'.exe':''));
    if(structured || upgrading){
      for(const task of result.plan)task.check_ids=[registeredWindowsCheck?'check:2':'A-1'];
      result.design='只新增 app.txt，沿用冻结的内容断言；最终派单只读复验，不修改公共接口';
    }
    if(staged){
      if(context.accepted.includes('BUILD')) {
        result.plan[0].id='BUILD-CHECK';
        result.plan[1].depends_on=['BUILD','BUILD-CHECK'];
      }
      result.plan=development.preparePlan(context,result.plan);
    }
    result.summary='逐阶段审核、实现和最终只读验证交付 app.txt';
  } else if(context.stage==='coverage') {
    assert.equal(args.read_only,true);
    result.action='accept';result.summary='计划覆盖交付文件与最终验证';
  } else if(context.stage==='execute') {
    if(context.task.kind!=='verification') {
      assert.equal(args.read_only,false);
      if(multiple&&context.task.id==='BUILD')assert.equal(fs.readFileSync(path.join(context.repositories.api.workspace,'app.txt'),'utf8'),contents);
      if(requirement.includes('probe-protected-file')) {
        assert.throws(()=>fs.writeFileSync(path.join(context.workspace,'README.md'),'unauthorized worker change'));
      }
      fs.writeFileSync(target,staged?development.implement(context.workspace,contents):contents);
    } else assert.equal(args.read_only,true);
    assert.equal(fs.readFileSync(target,'utf8'),contents);
    const log=path.join(context.execution_root,'actual-content.log');
    fs.writeFileSync(log,'实际读取 app.txt 并逐字断言通过\n');
    const artifacts=[log,target];
    if(service) {
      const artifact=path.join(context.workspace,'out','native-service'+(process.platform==='win32'?'.exe':''));
      if(context.task.kind!=='verification') {fs.mkdirSync(path.dirname(artifact),{recursive:true});fs.copyFileSync(process.env.AUTO_MONITOR_ACCEPTANCE_SERVICE,artifact);fs.chmodSync(artifact,0o755);}
      assert.deepEqual(fs.readFileSync(artifact),fs.readFileSync(process.env.AUTO_MONITOR_ACCEPTANCE_SERVICE));artifacts.push(artifact);
    }
    result.execution_results=[{check_id:acceptanceCheck,command:context.checks[acceptanceCheck]||'Node.js 读取交付文件并逐字断言',status:'passed',exit_code:0,stdout:log,stderr:'',artifacts}];
    if(structured)result.claims=context.workflow_contract.requirements.filter(row=>context.task.criterion_ids.includes(row.criterion_id)).map(row=>({
      ref_requirement:row.id,implementation:'app.txt:1 写入需求约定的完整内容',verification:log
    }));
    result.evidence=[log];result.summary='已读取 app.txt，内容断言通过';
  } else if(context.stage==='review') {
    assert.equal(args.read_only,true);
    assert.equal(fs.readFileSync(target,'utf8'),contents);
    // The pinned 0.1.0 Windows baseline predates the native file guards.
    if(process.platform!=='win32'||context.filesystem_receipt) {
      assert.throws(()=>fs.writeFileSync(target,'unauthorized reviewer change'));
    }
    if(requirement.includes('probe-readonly-new-file')) {
      fs.writeFileSync(path.join(context.workspace,'unexpected-reviewer-file.txt'),'must not be accepted');
    }
    const receipt=context.receipts[context.task.id];
    if(structured){
      const gate=context.workflow_contract.verification;
      assert.equal(gate.passed,true);
      assert.ok(gate.checks.length>0);
      assert.ok(gate.checks.every(check=>check.passed===true));
      result.evidence=gate.checks.map(check=>check.stdout).filter(Boolean);
    }else{
      assert.equal(receipt.execution_results[0].status,'passed');
      assert.equal(fs.readFileSync(receipt.execution_results[0].stdout,'utf8'),'实际读取 app.txt 并逐字断言通过\n');
      result.evidence=receipt.evidence;
    }
    if(process.platform!=='win32') {
      assert.throws(()=>fs.writeFileSync(path.join(context.workspace,'forbidden-review-write'),'must be denied'));
    }
    result.summary='独立核对文件与真实断言日志，接收当前候选';
  } else throw Error('Unexpected acceptance stage: '+context.stage);
  return result;
}
function respond(message) {
  if(message.id==null)return null;
  let result;
  if(message.method==='initialize')result={protocolVersion:'2025-11-25',capabilities:{tools:{}},serverInfo:{name:'controlled-native-agent',version:'1'}};
  else if(message.method==='tools/list')result={tools:[{name:'develop',description:'Controlled acceptance agent',inputSchema:{type:'object',required:['prompt','context','model','read_only']},annotations:{readOnlyHint:true}}]};
  else if(message.method==='tools/call') {
    assert.equal(message.params.name,'develop');
    result={content:[],structuredContent:agent(message.params.arguments)};
  } else return {jsonrpc:'2.0',id:message.id,error:{code:-32601,message:'Method not supported'}};
  return {jsonrpc:'2.0',id:message.id,result};
}
if(require.main===module) {
  readline.createInterface({input:process.stdin}).on('line',line=>{
    let message;
    try {message=JSON.parse(line);const response=respond(message);if(response)process.stdout.write(JSON.stringify(response)+'\n');}
    catch(error) {process.stderr.write(String(error.stack||error)+'\n');process.stdout.write(JSON.stringify({jsonrpc:'2.0',id:message?.id??null,error:{code:-32603,message:String(error)}})+'\n');}
  });
}
module.exports={respond,contents};
