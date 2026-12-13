// One scoped schedule form, executed by the native application.
function fields(form,disabled=false){
  let zone="UTC";try{zone=Intl.DateTimeFormat().resolvedOptions().timeZone||zone;}catch{}
  for(const [name,title,value,max] of [["cron","巡检频率（Cron）","*/15 * * * *",120],["timezone","时区",zone,80]]){
    const label=document.createElement("label"),input=document.createElement("input");label.textContent=title;input.name=name;input.value=value;input.defaultValue=value;input.required=true;input.maxLength=max;input.disabled=disabled;label.append(input);form.append(label);
  }
}
export function supervisionPanel(transport,taskId=null){
  const panel=document.createElement("details"),summary=document.createElement("summary"),form=document.createElement("form"),status=document.createElement("p"),error=document.createElement("p"),next=document.createElement("time"),last=document.createElement("p"),actions=document.createElement("div");
  panel.className="supervision-panel";panel.dataset.supervisionScope=taskId||"global";
  summary.textContent=taskId?"任务巡检":"全局巡检";status.setAttribute("role","status");status.textContent="尚未读取日程";
  error.setAttribute("role","alert");error.hidden=true;next.hidden=true;last.hidden=true;actions.className="form-actions";
  fields(form);const save=document.createElement("button"),toggle=document.createElement("button"),refresh=document.createElement("button");save.type="submit";toggle.type=refresh.type="button";save.textContent="保存日程";refresh.textContent="刷新日程";toggle.hidden=true;
  const note=document.createElement("p");note.textContent="程序运行期间自动巡检；关闭后停止执行。";actions.append(save,toggle,refresh);form.append(actions);panel.append(summary,status,next,last,note,form,error);
  let current=null,busy=false,loaded=false,creationError="";
  const labels={unconfigured:"尚未启用",active:"巡检已启用",paused:"巡检已暂停",expired:"日程已到期",completed:"日程已结束",unavailable:"巡检服务不可用"};
  const operation=(payload)=>taskId?transport.taskOperation(taskId,"supervision",payload):transport.serviceOperation("supervision",payload);
  async function update(payload={}){
    if(busy)return;busy=true;error.hidden=true;form.setAttribute("aria-busy","true");for(const control of form.querySelectorAll("input,button"))control.disabled=true;
    try{
      current=await operation(payload);loaded=true;status.textContent=labels[current.status]||current.status;
      for(const key of ["cron","timezone"])if(current[key])form.elements.namedItem(key).value=current[key];
      toggle.hidden=!["active","paused"].includes(current.status);toggle.textContent=current.status==="paused"?"恢复巡检":"暂停巡检";
      const date=current.next_run_at?new Date(current.next_run_at):null;next.hidden=!date||Number.isNaN(date.valueOf());
      if(!next.hidden){next.dateTime=date.toISOString();next.textContent=`下次巡检 ${date.toLocaleString(document.documentElement.lang,{timeZone:current.timezone})}`;next.title=current.timezone;}
      const report=current.last_report;last.hidden=!report?.inspected_at;
      if(!last.hidden){const tasks=report.tasks||[];const attention=report.attention||[];const changes=report.changes||[];last.textContent=`上次巡检 ${new Date(report.inspected_at).toLocaleString()} · ${tasks.length} 项任务 · ${changes.length} 项有变化${attention.length?` · ${attention.length} 项需关注：${attention.map(row=>`${row.name||row.id}（${row.reason||row.status}）`).join("；")}`:""}`;}
      if(current.id&&current.status!=="unavailable")creationError="";
      if(current.error||creationError){error.textContent=creationError||current.error;error.hidden=false;}
    }catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;status.textContent="日程操作未完成，请刷新核对";}
    finally{busy=false;form.removeAttribute("aria-busy");for(const control of form.querySelectorAll("input,button"))control.disabled=false;}
  }
  form.addEventListener("submit",event=>{event.preventDefault();void update({action:"save",...Object.fromEntries(new FormData(form))});});
  toggle.addEventListener("click",()=>{if(current)void update({action:current.status==="paused"?"resume":"pause"});});
  refresh.addEventListener("click",()=>void update());panel.addEventListener("toggle",()=>{if(panel.open&&!loaded)void update();});
  panel.showCreationFailure=(message)=>{creationError=message;panel.open=true;error.textContent=message;error.hidden=false;};
  return panel;
}
export function supervisionCreation(form){
  const root=form.querySelector("#supervision-create"),toggle=document.createElement("input"),label=document.createElement("label"),group=document.createElement("div");
  toggle.type="checkbox";toggle.name="enable-supervision";label.append(toggle,document.createTextNode("启用任务巡检"));fields(group,true);root.append(label,group);
  const update=()=>{for(const input of group.querySelectorAll("input"))input.disabled=!toggle.checked;};toggle.addEventListener("change",update);
  return {reset:update,input(){if(!toggle.checked)return null;return Object.fromEntries([...group.querySelectorAll("input")].map(input=>[input.name,input.value]));}};
}

export function recoveryFollowupPanel(task, transport, refreshTasks) {
  const panel = document.createElement("details");
  panel.className = "supervision-panel recovery-followup";
  panel.dataset.settingsSection = "recovery-followup";
  panel.innerHTML = `<summary>持续跟踪与恢复</summary>
    <p>等待目标配置时，从主项目根目录的已提交模板生成文件。目标须被 Git 忽略。</p>
    <form>
      <label>模板文件<input name="template" placeholder="runner.example.json" required maxlength="128"></label>
      <label>目标配置<input name="target" placeholder="runner.local.json" required maxlength="128"></label>
      <div class="form-actions"><button type="submit">保存并启用</button><button type="button" data-disable>关闭自动修复</button></div>
    </form>
    <p role="status"></p><p data-intervention aria-live="polite" hidden></p><p data-blocker hidden></p><p role="alert" hidden></p>`;
  const form = panel.querySelector("form");
  const status = panel.querySelector('[role="status"]');
  const error = panel.querySelector('[role="alert"]');
  const intervention = panel.querySelector("[data-intervention]");
  const blocker = panel.querySelector("[data-blocker]");
  const disable = form.querySelector("[data-disable]");
  let current = task.workflow?.recovery_followup;
  let dirty = false;
  let busy = false;

  function render() {
    status.textContent = current?.enabled ? "自动修复已启用" : "自动修复已关闭";
    disable.hidden = !current?.enabled;
    if (!dirty) {
      form.elements.namedItem("template").value = current?.rule?.template || "";
      form.elements.namedItem("target").value = current?.rule?.target || "";
    }
    const last = current?.last_intervention;
    intervention.hidden = !last;
    blocker.hidden = !last?.condition;
    if (last) {
      const labels = {applying: "正在恢复配置", restored: "配置已补齐", failed: "配置恢复失败"};
      intervention.textContent = `${labels[last.status]} · ${last.target} · ${new Date(last.at).toLocaleString()}${last.error ? ` · ${last.error}` : ""}`;
      blocker.textContent = last.condition;
    }
  }

  async function change(payload) {
    if (busy) return;
    busy = true;
    form.setAttribute("aria-busy", "true");
    for (const control of form.elements) control.disabled = true;
    error.hidden = true;
    try {
      current = await transport.taskOperation(task.id, "recovery-followup", payload);
      dirty = false;
      render();
      await refreshTasks();
    } catch (reason) {
      error.textContent = reason.message || String(reason);
      error.hidden = false;
    } finally {
      form.removeAttribute("aria-busy");
      for (const control of form.elements) control.disabled = false;
      busy = false;
    }
  }

  form.addEventListener("input", () => { dirty = true; });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void change({action: "save", ...Object.fromEntries(new FormData(form))});
  });
  disable.addEventListener("click", () => void change({action: "disable"}));
  panel.update = (updated) => {
    current = updated.workflow?.recovery_followup;
    if (current?.error) {
      error.textContent = current.error;
      error.hidden = false;
    }
    render();
  };
  panel.update(task);
  return panel;
}
