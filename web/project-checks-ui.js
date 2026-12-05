// The server discovers and reconstructs entries; the page only selects stable IDs.
export function projectChecks(form, transport) {
  const root=form.querySelector("#project-checks"),commands=form.elements.namedItem("checks");
  const scan=document.createElement("button"),preflight=document.createElement("button"),tools=document.createElement("div"),status=document.createElement("p"),list=document.createElement("div"),results=document.createElement("ul");
  scan.type=preflight.type="button";scan.textContent="扫描已有检查";preflight.textContent="预检所选检查";
  tools.className="check-actions";tools.append(scan,preflight);status.setAttribute("role","status");status.hidden=true;
  const options=document.createElement("details"),summary=document.createElement("summary"),label=document.createElement("label"),python=document.createElement("input");
  summary.textContent="扫描配置";label.textContent="Python 解释器（可选）";python.name="checks-python";python.type="text";label.append(python);options.append(summary,label);
  list.className="discovered-checks";results.className="check-preflight";results.setAttribute("aria-label","检查依赖预检结果");root.append(tools,options,status,list,results);
  let found=null,generation=0,busy=false,ownUpdate=false;
  const selected=new Set(),owned=new Set();
  const request=()=>({cwd:form.elements.namedItem("project-cwd").value.trim(),task_type:form.elements.namedItem("delivery-type").value,python:python.value.trim()});
  const key=()=>JSON.stringify(request());let sourceKey=key();
  const lines=()=>commands.value.split("\n").map((line)=>line.trim()).filter(Boolean);
  function buttons(){const enabled=form.elements.namedItem("task-kind").value==="agent";scan.disabled=busy||!enabled;preflight.disabled=busy||!enabled||!selected.size;}
  function message(text){status.textContent=text;status.hidden=!text;}
  function write(values){ownUpdate=true;try{commands.value=values.join("\n");commands.dispatchEvent(new Event("input",{bubbles:true}));}finally{ownUpdate=false;}}
  function invalidate(removeCommands=false){
    generation++;busy=false;
    if(removeCommands&&owned.size)write(lines().filter((command)=>!owned.has(command)));
    selected.clear();owned.clear();found=null;list.replaceChildren();results.replaceChildren();message("");sourceKey=key();buttons();
  }
  for(const input of [form.elements.namedItem("project-cwd"),form.elements.namedItem("delivery-type"),python]){
    for(const event of ["input","change"])input.addEventListener(event,()=>{if(key()!==sourceKey)invalidate(true);});
  }
  commands.addEventListener("input",()=>{if(ownUpdate||!selected.size)return;generation++;busy=false;selected.clear();owned.clear();for(const checkbox of list.querySelectorAll('input[type="checkbox"]'))checkbox.checked=false;results.replaceChildren();buttons();message("验收命令已修改，扫描选择已清除");});
  function selection(){
    if(!found||!selected.size)return null;
    if(sourceKey!==key()){invalidate(true);return null;}
    return {signature:found.signature,selected_ids:[...selected],python:found.python,task_type:found.task_type};
  }
  scan.addEventListener("click",async()=>{
    if(!request().cwd){message("请先填写项目绝对路径");return;}
    invalidate(true);const stamp=++generation,identity=key();busy=true;buttons();message("正在扫描");
    try{
      const value=await transport.serviceOperation("acceptance-scan",request());
      if(stamp!==generation||identity!==key())return;
      found=value;sourceKey=identity;message(value.checks.length?`发现 ${value.checks.length} 项检查` : "未发现已有检查入口");
      for(const check of value.checks){
        const row=document.createElement("section"),label=document.createElement("label"),checkbox=document.createElement("input"),title=document.createElement("span"),command=document.createElement("code"),effects=document.createElement("small");
        checkbox.type="checkbox";checkbox.dataset.checkId=check.id;title.textContent=check.title;label.append(checkbox,title);
        command.textContent=check.command;command.dataset.userContent="true";effects.textContent=check.effects;effects.dataset.userContent="true";row.append(label,command,effects);
        checkbox.addEventListener("change",()=>{
          generation++;busy=false;
          if(checkbox.checked){selected.add(check.id);const current=lines();if(!current.includes(check.command)){owned.add(check.command);write([...current,check.command]);}}
          else {selected.delete(check.id);if(owned.delete(check.command))write(lines().filter((command)=>command!==check.command));}
          results.replaceChildren();buttons();
        });list.append(row);
      }
      for(const warning of value.warnings||[]){const item=document.createElement("p");item.textContent=warning;list.append(item);}
      if(value.ci_sources?.length){const ci=document.createElement("details"),title=document.createElement("summary"),paths=document.createElement("pre");title.textContent="CI 检查来源";paths.className="workflow-detail";paths.textContent=value.ci_sources.join("\n");ci.append(title,paths);list.append(ci);}
    }catch(error){if(stamp===generation)message(`扫描失败：${error.message||error}`);}
    finally{if(stamp===generation){busy=false;buttons();}}
  });
  preflight.addEventListener("click",async()=>{
    const chosen=selection();if(!chosen)return;
    const stamp=++generation;busy=true;buttons();message("正在预检运行前提");results.replaceChildren();
    try{
      const value=await transport.serviceOperation("acceptance-preflight",{request:request(),selection:chosen});
      if(stamp!==generation)return;
      message(value.ready?"运行前提已具备，尚未执行检查":"缺少运行前提，可由 Worker 准备环境");
      for(const row of value.checks){const item=document.createElement("li");item.dataset.checkId=row.id;item.textContent=`${row.title} · ${row.status==="ready"?"运行前提已具备":row.errors.join("；")}${row.observations?.length?` · ${row.observations.join("；")}`:""}`;results.append(item);}
    }catch(error){if(stamp===generation)message(`预检失败：${error.message||error}`);}
    finally{if(stamp===generation){busy=false;buttons();}}
  });
  form.elements.namedItem("task-kind").addEventListener("change",()=>{if(form.elements.namedItem("task-kind").value!=="agent")invalidate(false);buttons();});
  buttons();return {update:buttons,reset:()=>{python.value="";invalidate();},selection};
}
