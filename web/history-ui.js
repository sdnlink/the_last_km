// Shared native delivery views. Reads are explicit; audit changes require a current preview.
const element=(tag,text)=>{const node=document.createElement(tag);if(text!=null)node.textContent=text;return node;};
function timestamp(value){const time=element('time');if(value){const date=new Date(value*1000);time.dateTime=date.toISOString();time.textContent=date.toLocaleString(document.documentElement.lang);}return time;}
const states={historical:'历史交付',historical_verified:'已校验历史结论',available:'已可用',partial:'待补验',pending:'待执行',live:'引用正常',archived:'已归档',changed:'引用已变化',missing:'引用缺失',verified:'已校验',not_recorded:'旧交付未保存 Git 结论'};
export function assignmentRecords(task,transport){
 const panel=element('details'),title=element('summary','派单与审查记录'),refresh=element('button','刷新派单记录'),body=element('ol'),notice=element('p');
 panel.className='assignment-records';panel.open=true;refresh.type='button';body.setAttribute('aria-label','派单与审查记录');notice.setAttribute('role','status');panel.append(title,refresh,notice,body);
 let busy=false,desired='',loaded=null;
 function field(parent,label,value){
  const section=element('section');section.append(element('h4',label));
  const values=Array.isArray(value)?value:[value];const list=element('ul');
  for(const text of values){const item=element('li',text);item.dataset.userContent='';list.append(item);}section.append(list);parent.append(section);
 }
 async function load(){
  if(busy)return;busy=true;refresh.disabled=true;notice.textContent='正在读取派单';const signature=desired;
  try{
   const detail=await transport.taskOperation(task.id,'detail'),checkpoint=detail.checkpoint,receipts=checkpoint.receipts||{},tasks=checkpoint.tasks||[];
   const requirements=receipts['/contract/spec']?.requirements||[];body.replaceChildren();
   for(const row of tasks){
    const contract=row,accepted=(checkpoint.accepted||[]).includes(row.id),worker=receipts[row.id],review=receipts[`/review/${row.id}`];
    const item=element('li'),heading=element('h3',`${row.id} · ${contract.objective||'未记录需求摘要'}`);item.dataset.assignmentId=row.id;heading.dataset.userContent='';
    const current=!accepted&&row.id===tasks.find(entry=>!(checkpoint.accepted||[]).includes(entry.id))?.id;
    if(current)item.setAttribute('aria-current','step');
    item.append(heading,element('p',accepted?'已接收':current?'当前派单':'待执行'));
    const linked=requirements.filter(requirement=>(contract.requirements||[]).includes(requirement.id)||(contract.criterion_ids||[]).includes(requirement.criterion_id));
    field(item,'需求',linked.length?linked.map(requirement=>`${requirement.id} · ${requirement.requirement}`):contract.objective||'未记录需求摘要');
    field(item,'期望结论',linked.length?linked.map(requirement=>requirement.acceptance):contract.verification?.length?contract.verification:contract.outputs||'未记录验收标准');
    if(row.depends_on?.length)field(item,'前置派单',row.depends_on);
    if(worker?.summary)field(item,'Worker 结论',worker.summary);
    field(item,'审查结论',review?.summary||(!accepted?'尚无审查结论':'已接收，未保存审查摘要'));
    if(review?.requests?.length)field(item,'待处理意见',review.requests);
    const ruling=receipts['/recovery/referee'];
    if(ruling?.task_id===row.id){field(item,'Referee 结论',ruling.summary);if(ruling.requests?.length)field(item,'恢复要求',ruling.requests);}
    body.append(item);
   }
   notice.textContent=tasks.length?`共 ${tasks.length} 条派单`:'尚未生成派单，当前仍在规划需求';loaded=signature;
  }catch(error){notice.textContent=error.message||String(error);}
  finally{busy=false;refresh.disabled=false;}
 }
 refresh.addEventListener('click',()=>void load());panel.addEventListener('toggle',()=>{if(panel.open)void load();});
 panel.update=next=>{desired=JSON.stringify([next.workflow?.updated_at,next.workflow?.calls,next.workflow?.phase,next.workflow?.accepted]);if(panel.open&&desired!==loaded)void load();};
 panel.update(task);return panel;
}
export function historyPanel(task,transport){
 const panel=element('details'),title=element('summary','业务交付'),refresh=element('button','刷新业务进度'),body=element('div'),error=element('p'),filterLabel=element('label','业务模块'),filter=element('select');panel.className='history-panel';refresh.type='button';filter.setAttribute('aria-label','筛选业务模块');filterLabel.append(filter);error.setAttribute('role','alert');error.hidden=true;panel.append(title,refresh,filterLabel,body,error);
 const dialog=element('dialog'),dialogTitle=element('h2','Git 交付详情'),close=element('button','关闭提交详情'),gitBody=element('div');dialog.className='git-detail-dialog';dialog.setAttribute('aria-label','Git 交付详情');close.type='button';close.addEventListener('click',()=>dialog.close());dialog.append(dialogTitle,close,gitBody);panel.append(dialog);
 let rows=[],publication=null,busy=false,status=task.status,desiredSignature='',loadedSignature=null;
 function fail(reason){error.hidden=false;error.textContent=reason.message||String(reason);}
 async function show(row){error.hidden=true;gitBody.replaceChildren(element('p','正在读取提交'));dialog.showModal();try{
  const result=await transport.taskOperation(task.id,'git-record',{delivery_id:row.delivery_id});gitBody.replaceChildren();
  const metadata=element('dl');for(const [label,value] of [['仓库',result.repository],[result.historical?'当前分支':'原分支',result.source_branch],['提交',result.commit],['候选树',result.tree],['作者',result.author],['提交说明',result.subject],[result.historical?'当前分支包含此提交':'原分支包含此提交',result.present_in_source?'是':'否']]){const valueNode=element('dd',value);if(!label.endsWith('包含此提交'))valueNode.dataset.userContent='';metadata.append(element('dt',label),valueNode);}const committed=element('dd');committed.append(timestamp(result.committed_at));metadata.append(element('dt','提交时间'),committed);gitBody.append(metadata);
  const audit=element('section'),heading=element('h3','审查结论');audit.append(heading,element('p',states[result.audit.status]||result.audit.status));
  if(result.audit.content){for(const [role,key] of [['Worker','worker'],['Reviewer','reviewer']]){const section=element('section'),text=element('p',result.audit.content[key]?.summary||'没有摘要');text.dataset.userContent='';section.append(element('h4',role),text);audit.append(section);}const full=element('details'),raw=element('pre',JSON.stringify(result.audit.content,null,2));raw.className='workflow-detail';raw.dataset.userContent='';full.append(element('summary','完整结论与版本绑定'),raw);audit.append(full);}gitBody.append(audit);
  for(const [label,text] of [['变更文件',result.files],['提交差异',result.patch]]){const section=element('section'),pre=element('pre',text);pre.className='git-patch';pre.dataset.userContent='';section.append(element('h3',label),pre);gitBody.append(section);}if(result.patch_truncated)gitBody.append(element('p','差异超过显示上限，仅显示已读取部分'));
 }catch(reason){gitBody.replaceChildren();const message=element('p',reason.message||String(reason));message.setAttribute('role','alert');gitBody.append(message);}}
 function render(){body.replaceChildren();if(publication?.task_branch){const destination=element('p',`任务分支：${publication.task_branch} → 原分支：${publication.source_branch} · ${publication.auto_merge?'已启用自动合回':'自动合回已关闭'}`);destination.dataset.userContent='';body.append(destination);}const selected=filter.value;for(const row of rows.filter(row=>!selected||row.module_id===selected)){
  const item=element('article'),heading=element('h3',`${row.id} · ${row.title||row.id}`);item.dataset.assignmentId=row.id;if(row.current)item.setAttribute('aria-current','step');heading.dataset.userContent='';item.append(heading,element('span',states[row.status]||row.status));
  const context=element('p',`${row.repository} · ${row.module_id||''}`);context.dataset.userContent='';item.append(context);if(row.accepted_at)item.append(timestamp(row.accepted_at));
  if(row.commit){const button=element('button','查看提交');button.type='button';button.setAttribute('aria-label',`查看提交 ${row.id}`);button.addEventListener('click',()=>void show(row));item.append(button,element('code',row.commit.slice(0,12)),element('span',row.status==='historical'?'历史提交':row.merged?'已合入原分支':'已提交到任务分支，未合回原分支'));}
  if(row.checks?.length){const checks=element('details'),list=element('ul');checks.append(element('summary','检查与证据'));for(const check of row.checks){const record=element('li',`${check.check_id} · ${check.status} · ${check.command}`);record.dataset.userContent='';for(const artifact of check.artifacts||[]){const path=element('div',artifact);path.dataset.userContent='';record.append(path);}list.append(record);}checks.append(list);item.append(checks);}body.append(item);
 }if(!body.childElementCount)body.append(element('p',rows.length?'此模块没有派单':'尚未生成派单'));}
 async function load(){if(busy)return;const requested=desiredSignature;busy=true;refresh.disabled=true;error.hidden=true;try{const result=await transport.taskOperation(task.id,'business-progress');rows=result.assignments;publication=result;const selected=filter.value;filter.replaceChildren(element('option','全部模块'));filter.options[0].value='';for(const id of [...new Set(rows.map(row=>row.module_id).filter(Boolean))]){const option=element('option',id);option.value=id;filter.append(option);}filter.value=[...filter.options].some(o=>o.value===selected)?selected:'';render();loadedSignature=requested;}catch(reason){fail(reason);}finally{busy=false;refresh.disabled=false;}}
 refresh.addEventListener('click',()=>void load());filter.addEventListener('change',render);panel.addEventListener('toggle',()=>{if(panel.open)void load();});
 const auditPanel=element('details'),operationLabel=element('label','操作'),operation=element('select'),preview=element('button','预览操作'),apply=element('button','执行操作'),resultBody=element('div'),receipt=element('p');auditPanel.className='audit-history';operation.setAttribute('aria-label','审计操作');for(const [id,text] of [['list','查看引用'],['migrate','迁移旧审计分支'],['cleanup','归档审计引用'],['restore','恢复审计引用']]){const option=element('option',text);option.value=id;operation.append(option);}operationLabel.append(operation);preview.type=apply.type='button';apply.disabled=true;receipt.setAttribute('role','status');auditPanel.append(element('summary','审计引用'),operationLabel,preview,apply,resultBody,receipt);panel.append(auditPanel);
 let plan=null,mutating=false;
 function controls(){preview.disabled=mutating;operation.disabled=mutating;apply.disabled=mutating||!plan||operation.value==='list'||!plan.repositories.some(row=>row.selected)||['Running','Pausing','Stopping'].includes(status);}
 function showPlan(value){resultBody.replaceChildren(timestamp(value.at));const list=element('ul');for(const row of value.repositories){const item=element('li',`${row.repository} · ${states[row.status]||row.status} · ${row.reason}`),reference=element('code',row.reference);item.append(reference);list.append(item);}if(!value.repositories.length)list.append(element('li','尚无审计引用'));resultBody.append(list);}
 operation.addEventListener('change',()=>{plan=null;receipt.textContent='';controls();});
 preview.addEventListener('click',async()=>{mutating=true;controls();error.hidden=true;receipt.textContent='';try{plan=await transport.taskOperation(task.id,'audit-history',{operation:operation.value});showPlan(plan);}catch(reason){plan=null;fail(reason);}finally{mutating=false;controls();}});
 apply.addEventListener('click',async()=>{if(!plan)return;mutating=true;controls();error.hidden=true;try{const result=await transport.taskOperation(task.id,'audit-history',{operation:operation.value,apply:true,revision:plan.revision});receipt.replaceChildren(document.createTextNode(result.errors.length?result.errors.map(row=>`${row.repository}：${row.error}`).join('；'):`已处理 ${result.changed_repositories.length} 个仓库`),timestamp(result.at));plan=null;await load();}catch(reason){fail(reason);plan=null;}finally{mutating=false;controls();}});
 panel.update=next=>{status=next.status;const workflow=next.workflow||{};desiredSignature=JSON.stringify([workflow.phase,workflow.calls,workflow.accepted,workflow.deliveries,workflow.binding]);controls();if(panel.open&&desiredSignature!==loadedSignature&&!dialog.open&&!body.contains(document.activeElement)&&!auditPanel.contains(document.activeElement)&&document.activeElement!==filter)void load();};return panel;
}
export function ordinaryProjectHistory(path, transport) {
  const panel = document.createElement("details");
  const title = document.createElement("summary");
  const list = document.createElement("ol");
  const notice = document.createElement("p");
  title.textContent = "项目版本记录";
  notice.setAttribute("role", "status");
  panel.append(title, notice, list);
  let stamp = "";
  let loaded;
  let busy = false;
  async function load() {
    if (!panel.open || busy || loaded === stamp) return;
    busy = true;
    const current = stamp;
    try {
      const {versions} = await transport.serviceOperation("project-history", {path});
      list.replaceChildren(...versions.map((version) => {
        const item = document.createElement("li");
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = "恢复为独立工作副本";
        const text = document.createElement("p");
        text.textContent = `${version.commit.slice(0, 12)} · ${version.summary} · ${new Date(version.at).toLocaleString()}`;
        button.addEventListener("click", async () => {
          button.disabled = true;
          try {
            const result = await transport.serviceOperation("project-history", {path, action:"restore", commit:version.commit});
            notice.textContent = result.workspace;
          } catch (error) { notice.textContent = error.message || String(error); }
          finally { button.disabled = false; }
        });
        item.append(text, button);
        return item;
      }));
      notice.textContent = versions.length ? "" : "暂无已验收版本";
      loaded = current;
    } catch (error) { notice.textContent = error.message || String(error); }
    finally { busy = false; }
  }
  panel.addEventListener("toggle", () => { if (panel.open) loaded = undefined; void load(); });
  panel.update = (deliveries) => {
    stamp = deliveries.filter(item => item.kind === "accepted").map(item => item.commit).join("/");
    void load();
  };
  return panel;
}
