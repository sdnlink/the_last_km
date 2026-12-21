// Shared native delivery views. Reads are explicit; audit changes require a current preview.
const element=(tag,text)=>{const node=document.createElement(tag);if(text!=null)node.textContent=text;return node;};
function timestamp(value){const time=element('time');if(value){const date=new Date(value*1000);time.dateTime=date.toISOString();time.textContent=date.toLocaleString(document.documentElement.lang);}return time;}
const states={historical:'历史交付',historical_verified:'已校验历史结论',available:'已可用',partial:'待补验',pending:'待执行',live:'引用正常',archived:'已归档',changed:'引用已变化',missing:'引用缺失',verified:'已校验',not_recorded:'旧交付未保存 Git 结论'};
// AM-CONTRACT UI-ROW: 按当前检查点展示派单与详设摘要，按需读取单条详情。
export function assignmentRecords(task,transport){
 const panel=element('section'),heading=element('h2','派单与审查记录'),toolbar=element('div'),refresh=element('button','刷新派单记录'),body=element('ol'),notice=element('p'),error=element('p');
 const search=element('input'),kind=element('select'),status=element('select');
 panel.className='assignment-records';panel.setAttribute('aria-label','派单与审查记录');toolbar.className='assignment-toolbar';
 search.type='search';search.placeholder='搜索编号或摘要';search.setAttribute('aria-label','搜索派单或详设');search.autocomplete='off';
 const options=(select,label,entries)=>{select.setAttribute('aria-label',label);for(const [value,text] of entries){const option=element('option',text);option.value=value;select.append(option);}};
 options(kind,'记录类型',[['assignment','开发派单'],['design','需求详设']]);
 options(status,'记录状态',[['','全部状态'],['current','当前派单'],['pending','待执行'],['accepted','已接收']]);
 refresh.type='button';body.setAttribute('aria-label','派单与审查记录');notice.setAttribute('role','status');error.setAttribute('role','alert');error.hidden=true;
 toolbar.append(kind,search,status,refresh);panel.append(heading,toolbar,notice,error,body);
 const dialog=element('dialog'),title=element('h3'),close=element('button','关闭详情'),content=element('div');
 dialog.className='assignment-dialog';dialog.setAttribute('aria-label','任务单详情');close.type='button';close.addEventListener('click',()=>dialog.close());
 const header=element('header');header.append(title,close);dialog.append(header,content);panel.append(dialog);
 let busy=false,active=false,desired='',loaded=null,checkpoint=null,current=null,selected=null,selectedTrigger=null;
 const labels={accepted:'已接收',current:'当前派单',pending:'待执行',draft:'待详设',submitted:'已提交详设',approved:'详设已通过',revise:'待修改'};
 const number=id=>id.replace(/^R(?=[0-9])/,'T-');
 function field(label,value){
  const values=(Array.isArray(value)?value:[value]).filter(value=>value!==undefined&&value!==null&&value!=='');
  if(!values.length)return;
  const section=element('section'),list=element('ul');section.append(element('h4',label));
  for(const value of values){const item=element('li',value);item.dataset.userContent='';list.append(item);}section.append(list);content.append(section);
 }
 function show(row,trigger){
  selected=row.id;selectedTrigger=trigger;title.textContent=row.id+' · '+row.title;title.dataset.userContent='';content.replaceChildren();
  field('状态',labels[row.state]);
  if(row.type==='design'){
   field('输入需求',row.detail?.input||row.raw.requirement);field('预期输出',row.detail?.expected_output||row.raw.acceptance);
   field('实现方案',row.detail?.solution);field('验证方式',row.detail?.verification);field('当前结论',row.detail?.conclusion);
   field('前置需求',row.raw.depends_on);field('审查结论',row.review?.evidence);
  }else{
   const {raw,linked,worker,review,ruling}=row;
   field('输入需求',linked.map(requirement=>requirement.id+' · '+requirement.requirement));field('输入',raw.inputs);
   field('预期输出',raw.outputs);field('验收标准',linked.length?linked.map(requirement=>requirement.acceptance):raw.verification);
   field('实施范围',raw.boundaries);field('验证方式',raw.verification);field('前置派单',raw.depends_on);
   field('修改文件',raw.edit_files);field('测试文件',raw.test_files);field('检查编号',raw.check_ids);
   field('Worker 结论',worker?.summary);field('审查结论',review?.summary|| (row.state==='accepted'?'已接收，未保存审查摘要':'尚无审查结论'));
   field('待处理意见',review?.requests);field('Referee 结论',ruling?.summary);field('恢复要求',ruling?.requests);
  }
  dialog.showModal();close.focus();
 }
 dialog.addEventListener('close',()=>{if(selectedTrigger?.isConnected)selectedTrigger.focus();else body.querySelector('li[data-assignment-id="'+CSS.escape(selected||'')+'"] button')?.focus();});
 function render(){
  if(!checkpoint)return;
  const receipts=checkpoint.receipts||{},tasks=checkpoint.tasks||[],accepted=new Set(checkpoint.accepted||[]);
  const spec=receipts['/contract/spec'],plan=receipts['/contract/work-plan'],requirements=spec?.requirements||[];
  const designs=kind.value==='design';status.hidden=designs;
  const frozenReview=receipts['/planning/design-review'];
  const source=designs?requirements.map(raw=>{
   const id=number(raw.id),reviewed=frozenReview?.spec_version===spec.version?frozenReview?.requirements?.[id]:null;
   const detail=plan?.worker_details?.[id]||reviewed?.detail,review=plan?.approved_details?.[id]||reviewed?.review;
   const state=review?.verdict==='accept'?'approved':review?.verdict==='revise'?'revise':detail?'submitted':'draft';
   return {type:'design',id,raw,detail,review,title:raw.requirement,state};
  }):tasks.map(raw=>{
   const linked=requirements.filter(requirement=>(raw.requirements||[]).includes(requirement.id)||(raw.requirement_number?number(requirement.id)===raw.requirement_number:(raw.criterion_ids||[]).includes(requirement.criterion_id)));
   const referee=receipts['/recovery/referee'];
   return {type:'assignment',id:raw.id,raw,linked,title:raw.objective||raw.id,state:accepted.has(raw.id)?'accepted':raw.id===current?'current':'pending',worker:receipts[raw.id],review:receipts['/review/'+raw.id],ruling:referee?.task_id===raw.id?referee:null};
  });
  const query=search.value.trim().toLocaleLowerCase();
  const matching=source.filter(row=>(designs||!status.value||status.value===row.state)&&(!query||[row.id,row.title,row.raw.module_id,row.raw.requirement_number,...(row.linked||[]).flatMap(req=>[req.id,number(req.id)])].join(' ').toLocaleLowerCase().includes(query)));
  const focused=body.contains(document.activeElement)?document.activeElement.closest('[data-assignment-id]')?.dataset.assignmentId:null;
  body.replaceChildren(...matching.map(row=>{
   const item=element('li'),identity=element('strong',row.id),summary=element('span',row.title),badge=element('span',labels[row.state]),open=element('button','详情');
   item.dataset.assignmentId=row.id;item.dataset.assignmentState=row.state;if(row.state==='current')item.setAttribute('aria-current','step');
   identity.className='assignment-number';summary.className='assignment-summary';summary.dataset.userContent='';badge.className='assignment-state';
   open.type='button';open.setAttribute('aria-label','查看 '+row.id+' 详情');open.addEventListener('click',()=>show(row,open));
   item.append(identity,summary,badge,open);return item;
  }));
  if(focused)body.querySelector('li[data-assignment-id="'+CSS.escape(focused)+'"] button')?.focus();
  notice.textContent=source.length?(matching.length?'显示 '+matching.length+' / '+source.length+' 条记录':'没有匹配的记录'):(designs?'尚未登记逐条需求':'尚未生成派单，当前仍在规划需求');
 }
 async function load(force=false){
  if(!active||!panel.isConnected||busy||(!force&&desired===loaded))return;
  busy=true;refresh.disabled=true;error.hidden=true;if(!checkpoint)notice.textContent='正在读取派单';const signature=desired;
  try{const result=await transport.taskOperation(task.id,'detail');checkpoint=result.checkpoint;current=result.current_assignment;loaded=signature;render();}
  catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;if(!checkpoint)notice.textContent='';}
  finally{busy=false;refresh.disabled=false;if(desired!==signature)void load();}
 }
 refresh.addEventListener('click',()=>void load(true));search.addEventListener('input',render);kind.addEventListener('change',render);status.addEventListener('change',render);
 panel.setActive=value=>{active=value;void load();};
 panel.update=next=>{desired=JSON.stringify([next.status,next.workflow?.calls,next.workflow?.phase,next.workflow?.accepted,next.workflow?.input_revision]);void load();};
 panel.update(task);return panel;
}
export function historyPanel(task,transport){
 const panel=element('details'),title=element('summary','业务交付'),refresh=element('button','刷新业务进度'),body=element('div'),error=element('p'),filterLabel=element('label','业务模块'),filter=element('select');
 panel.className='history-panel';body.className='delivery-list';refresh.type='button';filter.setAttribute('aria-label','筛选业务模块');filterLabel.append(filter);error.setAttribute('role','alert');error.hidden=true;
 const overview=element('dl'),toolbar=element('div'),search=element('input'),stateFilter=element('select'),notice=element('p'),destination=element('details'),destinationBody=element('p');
 body.tabIndex=-1;body.setAttribute('role','region');body.setAttribute('aria-label','交付任务列表');overview.className='delivery-overview';overview.setAttribute('aria-label','交付总览');toolbar.className='delivery-toolbar';search.type='search';search.placeholder='搜索任务或交付内容';search.setAttribute('aria-label','搜索交付任务');stateFilter.setAttribute('aria-label','筛选交付状态');notice.className='delivery-notice';notice.setAttribute('role','status');
 for(const [value,label] of [['','全部状态'],['available','已交付'],['current','当前任务'],['partial','待补验'],['pending','待执行']]){const option=element('option',label);option.value=value;stateFilter.append(option);}
 const metrics=[];for(const [value,label] of [['','全部任务'],['available','已交付'],['partial','待补验'],['pending','待交付']]){const group=element('div'),count=element('dd'),button=element('button','0');button.type='button';button.setAttribute('aria-label',value?`查看${label}任务列表`:'查看全部任务列表');button.dataset.deliveryFilter=value;button.addEventListener('click',()=>{search.value='';filter.value='';stateFilter.value=value;render();body.scrollIntoView({block:'start'});body.focus({preventScroll:true});});count.append(button);group.append(element('dt',label),count);overview.append(group);metrics.push(button);}
 destination.className='delivery-destination';destinationBody.dataset.userContent='';destination.append(element('summary','代码交付位置'),destinationBody);destination.hidden=true;
 toolbar.append(search,stateFilter,filterLabel,refresh);panel.append(title,overview,toolbar,notice,destination,body,error);
 const dialog=element('dialog'),dialogTitle=element('h2','Git 交付详情'),close=element('button','关闭提交详情'),gitBody=element('div');dialog.className='git-detail-dialog';dialog.setAttribute('aria-label','Git 交付详情');close.type='button';close.addEventListener('click',()=>dialog.close());dialog.append(dialogTitle,close,gitBody);panel.append(dialog);
 let rows=[],publication=null,busy=false,status=task.status,desiredSignature='',loadedSignature=null;
 const expanded=new Set();
 function rememberDisclosure(node,key){node.open=expanded.has(key);node.addEventListener('toggle',()=>{if(node.open)expanded.add(key);else expanded.delete(key);});}
 function fail(reason){error.hidden=false;error.textContent=reason.message||String(reason);}
 async function show(row){error.hidden=true;gitBody.replaceChildren(element('p','正在读取提交'));dialog.showModal();try{
  const result=await transport.taskOperation(task.id,'git-record',{delivery_id:row.delivery_id});gitBody.replaceChildren();
  const metadata=element('dl');for(const [label,value] of [['仓库',result.repository],[result.historical?'当前分支':'原分支',result.source_branch],['提交',result.commit],['候选树',result.tree],['作者',result.author],['提交说明',result.subject],[result.historical?'当前分支包含此提交':'原分支包含此提交',result.present_in_source?'是':'否']]){const valueNode=element('dd',value);if(!label.endsWith('包含此提交'))valueNode.dataset.userContent='';metadata.append(element('dt',label),valueNode);}const committed=element('dd');committed.append(timestamp(result.committed_at));metadata.append(element('dt','提交时间'),committed);gitBody.append(metadata);
  const audit=element('section'),heading=element('h3','审查结论');audit.append(heading,element('p',states[result.audit.status]||result.audit.status));
  if(result.audit.content){for(const [role,key] of [['Worker','worker'],['Reviewer','reviewer']]){const section=element('section'),text=element('p',result.audit.content[key]?.summary||'没有摘要');text.dataset.userContent='';section.append(element('h4',role),text);audit.append(section);}const full=element('details'),raw=element('pre',JSON.stringify(result.audit.content,null,2));raw.className='workflow-detail';raw.dataset.userContent='';full.append(element('summary','完整结论与版本绑定'),raw);audit.append(full);}gitBody.append(audit);
  for(const [label,text] of [['变更文件',result.files],['提交差异',result.patch]]){const section=element('section'),pre=element('pre',text);pre.className='git-patch';pre.dataset.userContent='';section.append(element('h3',label),pre);gitBody.append(section);}if(result.patch_truncated)gitBody.append(element('p','差异超过显示上限，仅显示已读取部分'));
 }catch(reason){gitBody.replaceChildren();const message=element('p',reason.message||String(reason));message.setAttribute('role','alert');gitBody.append(message);}}
 function render(){
  body.replaceChildren();
  auditSummary.textContent=`已验收 ${rows.filter(row=>row.accepted).length} 项任务，审查结论与证据引用保留在详情中。`;versionSummary.textContent=`${new Set(rows.map(row=>row.commit).filter(Boolean)).size} 个交付提交，版本绑定与完整记录可在详情中查看。`;
  const delivered=rows.filter(row=>row.status==='available').length,partial=rows.filter(row=>row.status==='partial').length;
  for(const [index,value] of [rows.length,delivered,partial,rows.filter(row=>row.status==='pending').length].entries())metrics[index].textContent=String(value);
  for(const button of metrics)button.setAttribute('aria-pressed',String(button.dataset.deliveryFilter===stateFilter.value&&!filter.value&&!search.value.trim()));
  destination.hidden=!publication?.task_branch;
  destinationBody.textContent=publication?.task_branch?`任务分支：${publication.task_branch} → 原分支：${publication.source_branch} · ${publication.auto_merge?'已启用自动合回':'自动合回已关闭'}`:'';
  const query=search.value.trim().toLocaleLowerCase();
  const visible=rows.filter(row=>(!filter.value||row.module_id===filter.value)&&(!stateFilter.value||(stateFilter.value==='current'?row.current:row.status===stateFilter.value))&&(!query||[row.id,row.title,row.outputs,row.summary,...(row.files||[])].join(' ').toLocaleLowerCase().includes(query)));
  notice.textContent=`显示 ${visible.length} / ${rows.length} 项任务`;
  for(const row of visible){
   const item=element('article'),header=element('header'),identity=element('div'),badge=element('span',row.status==='available'?'已交付':states[row.status]||row.status),heading=element('h3',row.title||row.id),number=element('span',row.id);
   item.className='delivery-card';item.dataset.assignmentId=row.id;item.dataset.deliveryState=row.status;item.setAttribute('aria-label',`交付任务 ${row.id}`);if(row.current)item.setAttribute('aria-current','step');
   header.className='delivery-card-header';identity.className='delivery-identity';number.className='delivery-number';number.dataset.userContent='';badge.className='delivery-state';identity.append(number,element('span',row.kind==='verification'?'独立验证':'任务交付'));header.append(identity,badge);heading.dataset.userContent='';item.append(header,heading);
   if(row.current){const current=element('span','当前任务');current.className='delivery-current';item.append(current);}
   const full=element('details'),context=element('p',[row.repository,row.module_id].filter(Boolean).join(' · '));
   const description=element('p',row.title||row.id),expected=element('p',row.outputs||'未记录交付说明');
   full.className='delivery-description';description.dataset.userContent=expected.dataset.userContent=context.dataset.userContent='';
   full.append(element('summary','任务详情'),description,context,element('h4','计划交付'),expected);
   if(row.summary){const summary=element('p',row.summary);summary.dataset.userContent='';full.append(element('h4',row.accepted?'交付结果':'阶段说明'),summary);}
   rememberDisclosure(full,row.id+'/description');
   if(row.files?.length){const files=element('ul');files.setAttribute('aria-label','交付产物');for(const file of row.files){const line=element('li',file);line.dataset.userContent='';files.append(line);}full.append(files);}
   if(row.checks?.length){const checks=element('details'),list=element('ul');checks.className='delivery-checks';rememberDisclosure(checks,`${row.id}/checks`);checks.append(element('summary','检查与证据'));for(const check of row.checks){const record=element('li',`${check.check_id} · ${check.status} · ${check.command}`);record.dataset.userContent='';for(const artifact of check.artifacts||[]){const path=element('div',artifact);path.dataset.userContent='';record.append(path);}list.append(record);}checks.append(list);full.append(checks);}
   const footer=element('footer'),location=element('span',row.commit?(row.status==='historical'?'历史提交':row.merged?'已合入原分支':'已提交到任务分支，未合回原分支'):'尚未交付');footer.className='delivery-card-footer';location.className='delivery-location';footer.append(location);
   if(row.accepted_at)footer.append(timestamp(row.accepted_at));
   if(row.commit){const button=element('button','查看提交');button.type='button';button.setAttribute('aria-label',`查看提交 ${row.id}`);button.addEventListener('click',()=>void show(row));const commit=element('code',row.commit.slice(0,12));commit.dataset.userContent='';button.append(commit);footer.append(button);}
   full.append(footer);item.append(full);body.append(item);
  }
  if(!visible.length){const empty=element('p',rows.length?'没有匹配的交付任务':'尚未生成派单');empty.className='delivery-empty';body.append(empty);}
 }
 async function load(){if(busy)return;const requested=desiredSignature;busy=true;refresh.disabled=true;error.hidden=true;notice.textContent='正在读取交付';try{const result=await transport.taskOperation(task.id,'business-progress');rows=result.assignments;publication=result;const selected=filter.value;filter.replaceChildren(element('option','全部模块'));filter.options[0].value='';for(const id of [...new Set(rows.map(row=>row.module_id).filter(Boolean))]){const option=element('option',id);option.value=id;filter.append(option);}filter.value=[...filter.options].some(o=>o.value===selected)?selected:'';render();loadedSignature=requested;}catch(reason){fail(reason);notice.textContent='交付读取失败，可重新刷新';}finally{busy=false;refresh.disabled=false;}}
 refresh.addEventListener('click',()=>void load());filter.addEventListener('change',render);stateFilter.addEventListener('change',render);search.addEventListener('input',render);panel.addEventListener('toggle',()=>{if(panel.open)void load();});
 const recordSummary=element('section'),recordDetail=element('section'),recordHeader=element('header'),recordBack=element('button','返回交付列表'),recordTitle=element('h2'),auditSummary=element('p'),versionSummary=element('p'),auditOpen=element('button','查看审计详情'),versionOpen=element('button','查看版本详情'),versionBody=element('pre'),versionRefresh=element('button','刷新交付版本');
 recordSummary.className='delivery-record-summary';recordDetail.className='delivery-record-detail';recordDetail.hidden=true;recordHeader.className='requirement-page-header';recordTitle.tabIndex=-1;recordBack.type=auditOpen.type=versionOpen.type=versionRefresh.type='button';versionBody.className='workflow-detail';versionBody.dataset.reportKind='delivery-manifest';
 for(const [label,text,button] of [['审计引用',auditSummary,auditOpen],['交付版本',versionSummary,versionOpen]]){const card=element('section');card.append(element('h3',label),text,button);recordSummary.append(card);}
 const versionPanel=element('section');versionPanel.append(versionRefresh,versionBody);recordHeader.append(recordBack,recordTitle);recordDetail.append(recordHeader);panel.append(recordSummary,recordDetail);
 function openRecord(name){panel.dataset.historyView=name;recordTitle.textContent=name==='audit'?'审计引用详情':'交付版本详情';recordDetail.hidden=false;auditPanel.hidden=name!=='audit';versionPanel.hidden=name!=='versions';panel.scrollIntoView({block:'start'});recordTitle.focus();}
 recordBack.addEventListener('click',()=>{const previous=panel.dataset.historyView;delete panel.dataset.historyView;recordDetail.hidden=true;(previous==='audit'?auditOpen:versionOpen).focus();});
 auditOpen.addEventListener('click',()=>openRecord('audit'));versionOpen.addEventListener('click',()=>{openRecord('versions');void loadVersions();});
 async function loadVersions(){versionRefresh.disabled=true;versionBody.textContent='正在读取交付版本';try{versionBody.textContent=JSON.stringify(await transport.taskOperation(task.id,'delivery-manifest'),null,2);versionBody.removeAttribute('role');}catch(reason){versionBody.textContent=reason.message||String(reason);versionBody.setAttribute('role','alert');}finally{versionRefresh.disabled=false;}}
 versionRefresh.addEventListener('click',()=>void loadVersions());
 const auditPanel=element('section'),operationLabel=element('label','操作'),operation=element('select'),preview=element('button','预览操作'),apply=element('button','执行操作'),resultBody=element('div'),receipt=element('p');auditPanel.className='audit-history';operation.setAttribute('aria-label','审计操作');for(const [id,text] of [['list','查看引用'],['migrate','迁移旧审计分支'],['cleanup','归档审计引用'],['restore','恢复审计引用']]){const option=element('option',text);option.value=id;operation.append(option);}operationLabel.append(operation);preview.type=apply.type='button';apply.disabled=true;receipt.setAttribute('role','status');auditPanel.append(operationLabel,preview,apply,resultBody,receipt);recordDetail.append(auditPanel,versionPanel);
 let plan=null,mutating=false;
 function controls(){preview.disabled=mutating;operation.disabled=mutating;apply.disabled=mutating||!plan||operation.value==='list'||!plan.repositories.some(row=>row.selected)||['Running','Pausing','Stopping'].includes(status);}
 function showPlan(value){resultBody.replaceChildren(timestamp(value.at));const list=element('ul');for(const row of value.repositories){const item=element('li',`${row.repository} · ${states[row.status]||row.status} · ${row.reason}`),reference=element('code',row.reference);item.append(reference);list.append(item);}if(!value.repositories.length)list.append(element('li','尚无审计引用'));resultBody.append(list);}
 operation.addEventListener('change',()=>{plan=null;receipt.textContent='';controls();});
 preview.addEventListener('click',async()=>{mutating=true;controls();error.hidden=true;receipt.textContent='';try{plan=await transport.taskOperation(task.id,'audit-history',{operation:operation.value});showPlan(plan);}catch(reason){plan=null;fail(reason);}finally{mutating=false;controls();}});
 apply.addEventListener('click',async()=>{if(!plan)return;mutating=true;controls();error.hidden=true;try{const result=await transport.taskOperation(task.id,'audit-history',{operation:operation.value,apply:true,revision:plan.revision});receipt.replaceChildren(document.createTextNode(result.errors.length?result.errors.map(row=>`${row.repository}：${row.error}`).join('；'):`已处理 ${result.changed_repositories.length} 个仓库`),timestamp(result.at));plan=null;await load();}catch(reason){fail(reason);plan=null;}finally{mutating=false;controls();}});
 panel.update=next=>{status=next.status;const workflow=next.workflow||{};desiredSignature=JSON.stringify([workflow.phase,workflow.calls,workflow.accepted,workflow.deliveries,workflow.binding]);controls();if(panel.open&&!panel.closest('[role="tabpanel"]')?.hidden&&desiredSignature!==loadedSignature&&!dialog.open&&!panel.contains(document.activeElement))void load();};return panel;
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
