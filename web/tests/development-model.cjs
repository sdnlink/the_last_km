// Test-only preparation provider; every artifact is submitted and reviewed by real role turns.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const stages = ['design_document','scaffold','pseudocode','function_contracts'];
const source = 'delivery.cjs';
const signature = 'function deliver()';
const comment = '无参数；返回约定的交付文本；无外部副作用；异常保留；覆盖 main:1 和 req:1:1';
const skeleton = `${signature} { throw new Error('not implemented'); }\nmodule.exports = deliver;\n`;
// Expand the explicit test plan, preserving business IDs and repository dependencies.
function preparePlan(context, plan) {
  const repositories = [...new Set(plan.map(task=>task.repository||'main'))];
  const preparation = [];
  for (const repository of repositories) {
    let previous;
    for (const stage of stages) {
      const id = `PREP-${repository}-${stage}`;
      const file = `docs/development/${stage}.json`;
      const template={...plan.find(task=>(task.repository||'main')===repository)};
      delete template.kind;delete template.publication_source_task;
      preparation.push({...template,id,repository,
        file,symbol:stage,delivery_scope:'function',criterion_ids:['main:1','req:1:1'],
        depends_on:previous?[previous]:[],edit_files:['scaffold','function_contracts'].includes(stage)?[source]:[],
        development_stage:stage,development_artifact:file,dispatch_requirements:null,
        check_ids:[(context.workflow_contract?.frozen_spec?.requirements||context.workflow_contract?.requirements)?.flatMap(row=>row.precheck_ids||[])[0]||plan[0].check_ids[0]],
        objective:`完成并独立审核 ${repository} 的 ${stage}`,verification:['核对阶段产物、真实源码和需求映射']});
      previous=id;
    }
  }
  for(const task of plan) {
    task.development_stage=task.kind==='verification'?'verification':'implementation';
    task.development_artifact='';
    task.depends_on=[...new Set([...task.depends_on,...repositories.map(repo=>`PREP-${repo}-function_contracts`)])];
    if(task.kind!=='verification') {
      task.file=source;task.symbol='deliver';task.edit_files=[...task.edit_files,source];
    }
  }
  return [...preparation,...plan];
}
function artifact(stage) {
  return {version:1,stage,criterion_ids:['main:1','req:1:1'],
    content:'生成交付文本的纯函数；复用 Node.js，无新增依赖；只修改当前产物，失败保留原候选；逐阶段独立审核。',
    functions:stage==='design_document'?[]:[{id:'deliver',file:source,symbol:'deliver',signature,
      criterion_ids:['main:1','req:1:1'],steps:stage==='scaffold'?[]:['返回约定的完整文本','调用方写入 app.txt 并逐字断言','写入失败向上传递'],
      comment:stage==='function_contracts'?comment:''}]};
}
// Handle only preparation turns. Implementation and final checks remain in the business provider.
function preparationTurn(context,result) {
  const stage=context.task?.development_stage;
  if(!stages.includes(stage))return false;
  const file=path.join(context.workspace,context.task.development_artifact);
  if(context.stage==='execute' && !context.read_only) {
    fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,JSON.stringify(artifact(stage),null,2));
    if(stage==='scaffold')fs.writeFileSync(path.join(context.workspace,source),skeleton);
    if(stage==='function_contracts') {
      assert.equal(fs.readFileSync(path.join(context.workspace,source),'utf8'),skeleton);
      fs.writeFileSync(path.join(context.workspace,source),`// AM-CONTRACT deliver: ${comment}\n${skeleton}`);
    }
    result.evidence=[file];result.summary=`提交 ${stage} 的真实产物`;
  }else if(context.stage==='review') {
    assert.deepEqual(JSON.parse(fs.readFileSync(file,'utf8')),artifact(stage));
    if(stage!=='design_document')assert.ok(fs.readFileSync(path.join(context.workspace,source),'utf8').includes(signature));
    result.action='accept';result.evidence=[file];result.summary=`独立核对 ${stage} 的产物和源码`;
  }else return false;
  const log=path.join(context.execution_root,'stage-check.log');
  assert.deepEqual(JSON.parse(fs.readFileSync(file,'utf8')),artifact(stage));
  fs.writeFileSync(log,`Verified ${stage} artifact and function inventory\n`);
  if(context.stage==='execute' && Array.isArray(context.workflow_contract?.requirements))result.claims=context.workflow_contract.requirements.filter(row=>context.task.criterion_ids.includes(row.criterion_id)).map(row=>({ref_requirement:row.id,implementation:file,verification:log}));
  result.execution_results=[{check_id:context.task.check_ids[0],command:'Node.js validates stage artifact and function inventory',status:'passed',exit_code:0,stdout:log,stderr:'',artifacts:[log,file]}];
  return true;
}
// Preserve the reviewed signature and contract while replacing only the placeholder body.
function implement(root,contents) {
  const file=path.join(root,source);
  assert.equal(fs.readFileSync(file,'utf8'),`// AM-CONTRACT deliver: ${comment}\n${skeleton}`);
  fs.writeFileSync(file,`// AM-CONTRACT deliver: ${comment}\n${signature} { return ${JSON.stringify(contents)}; }\nmodule.exports = deliver;\n`);
  const vm=require('node:vm');
  const sandbox={module:{exports:{}}};
  vm.runInNewContext(fs.readFileSync(file,'utf8'),sandbox,{filename:file});
  return sandbox.module.exports();
}
module.exports={preparePlan,preparationTurn,implement,stages};
