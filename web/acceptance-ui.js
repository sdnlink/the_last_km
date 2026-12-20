// AM-CONTRACT VIEW1: 按冻结规格显示编号、业务要求和预期结果，标注当前/历史版本及来源；纯文本渲染，不将提案当批准。 验收：UI1
// One acceptance editor and evidence view shared by HTTP and Tauri.
const lines=(text)=>text.split("\n").map((value)=>value.trim()).filter(Boolean);
const ids=(text)=>text.split(/[,，\n]/).map((value)=>value.trim()).filter(Boolean);
export function frozenRequirementsView() {
  const section=document.createElement('section'),heading=document.createElement('h3'),version=document.createElement('p'),list=document.createElement('ol'),sources=document.createElement('p');
  section.className='frozen-requirements';section.setAttribute('aria-label','业务需求与预期结果');heading.textContent='业务需求与预期结果';version.setAttribute('role','status');sources.dataset.userContent='';section.append(heading,version,list,sources);let previous='';
  section.update=detail=>{
    const checkpoint=detail.checkpoint||{},spec=checkpoint.receipts?.['/contract/spec'],sourceIds=Object.keys(checkpoint.receipts||{}).filter(key=>key.startsWith('/input/'));
    const key=JSON.stringify([spec,checkpoint.binding?.input_revision,sourceIds]);if(key===previous)return;previous=key;
    section.hidden=!spec?.requirements?.length;if(section.hidden)return;
    const current=spec.input_revision===checkpoint.binding?.input_revision;
    version.textContent=`${current?'当前冻结版本':'上一版本，等待新需求评审'} · ${spec.version||'未记录版本'}`;
    version.dataset.userContent='';sources.textContent=`需求来源：完整需求与附件${sourceIds.length?' · '+sourceIds.join(' · '):''}`;
    list.replaceChildren(...spec.requirements.map(requirement=>{
      const item=document.createElement('li'),title=document.createElement('h4'),expected=document.createElement('p');item.dataset.requirementId=requirement.id;title.textContent=`${requirement.id} · ${requirement.requirement}`;expected.textContent=requirement.acceptance;title.dataset.userContent=expected.dataset.userContent='';expected.className='requirement-expected';item.append(title,expected);return item;
    }));
  };
  section.hidden=true;return section;
}
export function acceptanceEditor(root, discovery) {
  const manageLabel=document.createElement("label"),manage=document.createElement("input");
  manage.type="checkbox";
  manageLabel.append(manage,"先确认方案，再逐模块验收");
  root.append(manageLabel);
  const checkCatalog=document.createElement("div");checkCatalog.className="checks-catalog";checkCatalog.setAttribute("aria-label","已登记检查");root.append(checkCatalog);
  function updateChecks(){
    const checks=discovery.commands();checkCatalog.hidden=!checks.length;
    checkCatalog.replaceChildren(...checks.map((command,index)=>{
      const row=document.createElement("div"),id=document.createElement("code"),text=document.createElement("span");
      id.textContent=`check:${index+1}`;text.textContent=command;text.dataset.userContent="true";row.append(id,text);return row;
    }));
  }
  discovery.onChange(updateChecks);updateChecks();
  const lists={};
  for(const [kind,title,buttonText] of [["modules","业务模块","添加业务模块"],["requirements","逐条需求","添加需求验收项"]]){
    const group=document.createElement("section"),heading=document.createElement("h3"),list=document.createElement("div"),button=document.createElement("button");
    heading.textContent=title;button.type="button";button.textContent=buttonText;lists[kind]=list;
    button.addEventListener("click",()=>add(kind));group.append(heading,list,button);root.append(group);
  }
  function add(kind){
    const row=document.createElement("fieldset");row.dataset.acceptanceKind=kind;
    const fields=kind==="modules"?[["id","模块编号"],["title","模块名称"],["acceptance","模块验收标准（每行一项）","textarea"],["depends_on","依赖模块编号（逗号分隔）"],["checks","检查编号（逗号分隔）"],["files","模块文件范围（每行一项）","textarea"]]:[["id","需求编号"],["text","需求验收内容","textarea"],["module_ids","关联模块编号（逗号分隔）"],["checks","检查编号（逗号分隔）"],["evidence_paths","证据文件路径（每行一项）","textarea"]];
    for(const [name,title,type] of fields){
      const label=document.createElement("label"),input=document.createElement(type||"input");label.textContent=title;input.dataset.field=name;
      input.required=["id","title","acceptance","text","module_ids"].includes(name);
      if(type)input.rows=2;else input.type="text";
      if(name==="id"){input.maxLength=64;input.pattern="[A-Za-z0-9][A-Za-z0-9_.-]*";}
      label.append(input);row.append(label);
    }
    if(kind==="modules"){
      const label=document.createElement("label"),signoff=document.createElement("input");
      signoff.type="checkbox";signoff.dataset.manualSignoff="";label.append(signoff,"验收后由我签收");
      label.hidden=manageLabel.hidden;
      signoff.addEventListener("change",()=>{if(signoff.checked)manage.checked=true;});
      row.append(label);
    }
    const remove=document.createElement("button");remove.type="button";remove.textContent=kind==="modules"?"移除业务模块":"移除需求验收项";remove.className="remove-module";remove.addEventListener("click",()=>row.remove());row.append(remove);lists[kind].append(row);
    row.querySelector("input").focus();
  }
  return {
    setManualApproval(enabled){
      manageLabel.hidden=!enabled;
      for(const signoff of root.querySelectorAll('[data-manual-signoff]'))signoff.closest('label').hidden=!enabled;
    },
    reset(){manage.checked=false;for(const list of Object.values(lists))list.replaceChildren();updateChecks();},
    input(){
      const value={};
      for(const [kind,list] of Object.entries(lists))value[kind]=[...list.children].map((row)=>Object.fromEntries([...row.querySelectorAll("[data-field]")].map((input)=>{
        const key=input.dataset.field;return [key,["id","title","text"].includes(key)?input.value.trim():["acceptance","files","evidence_paths"].includes(key)?lines(input.value):ids(input.value)];
      })));
      value.managed_plan=!manageLabel.hidden&&manage.checked;
      if(value.managed_plan)value.manual_module_acceptance=[...lists.modules.children]
        .filter(row=>row.querySelector("[data-manual-signoff]").checked)
        .map(row=>row.querySelector('[data-field="id"]').value.trim());
      return value;
    },
  };
}

export function acceptanceView(){
  const section=document.createElement("details"),summary=document.createElement("summary"),body=document.createElement("div");
  section.className="acceptance-view";summary.textContent="模块与逐条需求验收";section.append(summary,body);
  let previous="";
  section.update=(catalog)=>{
    section.hidden=!catalog?.configured;
    const next=JSON.stringify(catalog);if(next===previous||section.hidden)return;previous=next;
    body.replaceChildren();
    for(const [key,title] of [["modules","业务模块"],["requirements","逐条需求"]]){
      const heading=document.createElement("h3"),list=document.createElement("ol");heading.textContent=title;list.className="acceptance-items";
      for(const item of catalog[key]||[]){
        const row=document.createElement("li"),label=document.createElement("strong"),status=document.createElement("span"),description=document.createElement("p");
        row.dataset.acceptanceId=item.id;row.dataset.acceptanceKind=key;label.textContent=`${item.id} · ${item.title||item.text}`;label.dataset.userContent="true";
        status.className="status";status.dataset.state=item.status==="accepted"?"Succeeded":"Pending";status.textContent=item.status==="accepted"?"已验收":"待验收";row.append(label,status);
        description.dataset.userContent="true";description.textContent=(item.acceptance||[]).join("\n");if(description.textContent)row.append(description);
        if(item.depends_on?.length||item.module_ids?.length){const refs=document.createElement("small");refs.dataset.userContent="true";refs.textContent=(item.depends_on||item.module_ids).join(" · ");row.append(refs);}
        for(const delivery of item.deliveries||[]){
          const evidence=document.createElement("details"),name=document.createElement("summary"),raw=document.createElement("pre");
          name.textContent=`${delivery.task_id} · ${new Date(delivery.accepted_at*1000).toLocaleString()}`;name.dataset.userContent="true";
          raw.className="workflow-detail";raw.textContent=JSON.stringify({repository:delivery.repository,commit:delivery.commit,tree:delivery.tree,conclusion:delivery.conclusion,approval:delivery.approval,checks:delivery.checks,evidence:delivery.evidence},null,2);evidence.append(name,raw);row.append(evidence);
        }
        list.append(row);
      }
      body.append(heading,list);
    }
  };section.hidden=true;return section;
}

function drawingViewer(taskId, transport, revision, paths) {
  const view = document.createElement("div");
  view.className = "drawing-viewer";
  const label = document.createElement("label");
  label.textContent = "图纸或说明";
  const select = document.createElement("select");
  select.setAttribute("aria-label", label.textContent);
  label.append(select);
  const placeholder = document.createElement("option");
  placeholder.value = "";
  placeholder.textContent = "选择产物";
  select.append(placeholder);
  for (const path of paths) {
    const option = document.createElement("option");
    option.value = path;
    option.textContent = path;
    select.append(option);
  }
  const preview = document.createElement("div");
  preview.setAttribute("aria-live", "polite");
  select.addEventListener("change", async () => {
    const path = select.value;
    preview.replaceChildren();
    if (!path) return;
    try {
      const file = await transport.taskOperation(taskId, "design-preview", {revision,path});
      if (select.value !== path) return;
      if (["svg","png"].includes(file.format)) {
        const image = document.createElement("img");
        image.src = `data:image/${file.format === "svg" ? "svg+xml" : "png"};base64,${file.base64}`;
        image.alt = path;
        preview.append(image);
      } else {
        const text = document.createElement("pre");
        text.className = "workflow-detail";
        text.textContent = new TextDecoder().decode(Uint8Array.from(atob(file.base64), byte => byte.charCodeAt(0)));
        preview.append(text);
      }
    } catch (error) {
      if (select.value === path) preview.textContent = error.message || String(error);
    }
  });
  view.append(label, preview);
  return view;
}

export function designDelivery(taskId, transport) {
  const panel = document.createElement("details");
  const title = document.createElement("summary");
  const body = document.createElement("div");
  title.textContent = "设计图纸";
  panel.append(title, body);
  let revision;
  let loaded;
  async function load() {
    if (!panel.open || loaded === revision) return;
    const current = revision;
    try {
      const value = await transport.taskOperation(taskId, "design-artifacts");
      if (revision !== current) return;
      const paths = value.artifacts || [];
      if (paths.length) body.replaceChildren(drawingViewer(taskId, transport, value.revision, paths));
      else body.textContent = "待签收设计交付";
      loaded = current;
    } catch (error) { body.textContent = error.message || String(error); }
  }
  panel.addEventListener("toggle", () => void load());
  panel.update = (deliveries) => {
    revision = [...deliveries].reverse().find(row=>row.kind==="accepted" && row.delivery_scope==="requirement")?.tree || "pending";
    void load();
  };
  return panel;
}

export function planApproval(taskId,transport,refresh) {
  const section=document.createElement("details"),title=document.createElement("summary"),
    body=document.createElement("div"),message=document.createElement("p"),confirm=document.createElement("button");
  title.textContent="开发方案与验收确认";
  section.className="plan-approval";
  section.dataset.settingsSection="requirements";
  confirm.type="button";
  message.setAttribute("role","status");
  section.append(title,body,confirm,message);
  let current=null,loaded="",shown=null,busy=false;
  let designOption = null;
  function show(value) {
    designOption = null;
    const plan=value.plan;
    if(value.status==="module_pending"){
      const heading=document.createElement("p"),report=document.createElement("pre");
      heading.textContent=`模块 ${value.signoff.module_id} · 候选 ${value.signoff.tree}`;
      report.className="workflow-detail";
      report.textContent=JSON.stringify({
        conclusion:value.signoff.review.summary,evidence:value.signoff.review.evidence,
        checks:value.signoff.execution_results,
      },null,2);
      body.replaceChildren(heading,report);
      confirm.textContent="签收模块并继续";
      if (value.signoff.design) {
        body.append(drawingViewer(taskId, transport, value.revision, value.signoff.design.artifacts));
        if (value.signoff.module_id === "concept") {
          const label = document.createElement("label");
          label.textContent = "选择设计方案";
          designOption = document.createElement("select");
          designOption.setAttribute("aria-label", label.textContent);
          const prompt = document.createElement("option");
          prompt.value = "";
          prompt.textContent = "请选择方案";
          designOption.append(prompt);
          for (const choice of value.signoff.design.options) {
            const option = document.createElement("option");
            option.value = choice;
            option.textContent = choice;
            designOption.append(option);
          }
          label.append(designOption);
          body.append(label);
          confirm.textContent = "确认设计方案并继续";
        } else {
          confirm.textContent = "签收图纸并交付";
        }
      }
      confirm.hidden=false;
      return;
    }
    confirm.hidden=value.status!=="plan_pending";
    confirm.textContent=value.change?"确认新版方案并继续":"确认方案并继续";
    if(!plan){body.textContent=value.reason||"正在准备开发方案";return;}
    const version=document.createElement("p"),scope=document.createElement("p"),modules=document.createElement("ol");
    version.textContent=`${value.status==="plan_pending"?"待确认版本":value.source==="reviewer"?"审核通过版本":"已确认版本"} ${value.revision.slice(0,12)}`;
    scope.textContent=plan.design_brief?"签收图纸后写回设计目录":plan.auto_merge?"每个派单验收交付后合入 main":"交付至任务分支";
    for(const module of plan.catalog.modules){
      const item=document.createElement("li"),name=document.createElement("strong"),criteria=document.createElement("p");
      name.textContent=`${module.id} · ${module.title}`;
      criteria.textContent=module.acceptance.join("；");
      item.append(name,criteria);
      if(plan.manual_module_acceptance.includes(module.id))item.append("需要人工签收");
      modules.append(item);
    }
    const assignments=document.createElement("ol");
    for(const task of plan.tasks){
      const item=document.createElement("li");
      item.textContent=`${task.id} · ${task.module_id} · ${task.objective}（${task.criterion_ids?.join("、")||""}）`;
      assignments.append(item);
    }
    body.replaceChildren(version,scope,modules,assignments);
    if (plan.design_project_review?.summary) {
      const summary = document.createElement("p");
      summary.textContent = plan.design_project_review.summary;
      const questions = document.createElement("ul");
      for (const question of plan.design_project_review.requests || []) {
        const item = document.createElement("li");
        item.textContent = question;
        questions.append(item);
      }
      version.after(summary);
      if (questions.children.length) summary.after(questions);
    }
    if(value.reason){
      const reason=document.createElement("p");reason.textContent=value.reason;version.after(reason);
    }
    const details=document.createElement("details"),label=document.createElement("summary"),raw=document.createElement("pre");
    raw.className="workflow-detail";
    if(value.previous){
      label.textContent="查看变更内容";
      const changes=Object.fromEntries(Object.entries(plan)
        .filter(([key,after])=>JSON.stringify(value.previous[key])!==JSON.stringify(after))
        .map(([key,after])=>[key,{"原方案":value.previous[key],"新版方案":after}]));
      raw.textContent=JSON.stringify(changes,null,2);
    }else{
      label.textContent="查看完整方案";
      raw.textContent=JSON.stringify(plan,null,2);
    }
    details.append(label,raw);body.append(details);
  }
  async function load(){
    if(!section.open||!current||busy)return;
    const key=JSON.stringify(current);
    if(key===loaded)return;
    busy=true;confirm.disabled=true;
    try{
      const value=await transport.taskOperation(taskId,"plan-approval")||{status:"unavailable",reason:"当前任务通过补充需求确认业务决定，尚无待确认的执行方案。"};
      if(key===JSON.stringify(current)){show(value);shown=value;loaded=key;}
    }catch(error){message.textContent=error.message||String(error);}
    finally{busy=false;confirm.disabled=!shown||shown.revision!==current?.revision;}
  }
  section.addEventListener("toggle",load);
  section.update=value=>{
    current=value||{status:"unavailable"};section.hidden=false;
    void load();
  };
  confirm.addEventListener("click",async()=>{
    if(busy||!shown?.revision||shown.revision!==current?.revision||shown.status!==current.status)return;
    if (designOption && !designOption.value) {
      message.textContent = "请先选择设计方案";
      designOption.focus();
      return;
    }
    busy=true;confirm.disabled=true;
    try{
      await transport.taskOperation(taskId,shown.status==="module_pending"?"approve-module":"approve-plan",{revision:shown.revision,resume:true,...(designOption?{design_option:designOption.value}:{})});
      message.textContent="确认和续跑请求已保存";
    }catch(error){
      message.textContent=error.message||String(error);
    }finally{busy=false;confirm.disabled=false;await refresh();}
  });
  section.hidden=true;confirm.hidden=true;
  return section;
}
