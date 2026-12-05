// One acceptance editor and evidence view shared by HTTP and Tauri.
const lines=(text)=>text.split("\n").map((value)=>value.trim()).filter(Boolean);
const ids=(text)=>text.split(/[,，\n]/).map((value)=>value.trim()).filter(Boolean);
export function acceptanceEditor(root, checksInput) {
  const checkCatalog=document.createElement("div");checkCatalog.className="checks-catalog";checkCatalog.setAttribute("aria-label","已登记检查");root.append(checkCatalog);
  function updateChecks(){
    const checks=lines(checksInput.value);checkCatalog.hidden=!checks.length;
    checkCatalog.replaceChildren(...checks.map((command,index)=>{
      const row=document.createElement("div"),id=document.createElement("code"),text=document.createElement("span");
      id.textContent=`check:${index+1}`;text.textContent=command;text.dataset.userContent="true";row.append(id,text);return row;
    }));
  }
  checksInput.addEventListener("input",updateChecks);updateChecks();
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
    const remove=document.createElement("button");remove.type="button";remove.textContent=kind==="modules"?"移除业务模块":"移除需求验收项";remove.className="remove-module";remove.addEventListener("click",()=>row.remove());row.append(remove);lists[kind].append(row);
    row.querySelector("input").focus();
  }
  return {
    reset(){for(const list of Object.values(lists))list.replaceChildren();updateChecks();},
    input(){
      const value={};
      for(const [kind,list] of Object.entries(lists))value[kind]=[...list.children].map((row)=>Object.fromEntries([...row.querySelectorAll("[data-field]")].map((input)=>{
        const key=input.dataset.field;return [key,["id","title","text"].includes(key)?input.value.trim():["acceptance","files","evidence_paths"].includes(key)?lines(input.value):ids(input.value)];
      })));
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
          raw.className="workflow-detail";raw.textContent=JSON.stringify({repository:delivery.repository,commit:delivery.commit,tree:delivery.tree,checks:delivery.checks,evidence:delivery.evidence},null,2);evidence.append(name,raw);row.append(evidence);
        }
        list.append(row);
      }
      body.append(heading,list);
    }
  };section.hidden=true;return section;
}
