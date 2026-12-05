// One scoped schedule form; Paseo remains the source of execution state.
function fields(form,disabled=false){
  let zone="UTC";try{zone=Intl.DateTimeFormat().resolvedOptions().timeZone||zone;}catch{}
  for(const [name,title,value,max] of [["cron","巡检频率（Cron）","*/15 * * * *",120],["timezone","时区",zone,80],["provider","执行器 / 模型","codex",160]]){
    const label=document.createElement("label"),input=document.createElement("input");label.textContent=title;input.name=name;input.value=value;input.defaultValue=value;input.required=true;input.maxLength=max;input.disabled=disabled;label.append(input);form.append(label);
  }
}
export function supervisionPanel(transport,taskId=null){
  const panel=document.createElement("details"),summary=document.createElement("summary"),form=document.createElement("form"),status=document.createElement("p"),error=document.createElement("p"),next=document.createElement("time"),actions=document.createElement("div");
  panel.className="supervision-panel";panel.dataset.supervisionScope=taskId||"global";
  summary.textContent=taskId?"任务巡检":"全局巡检";status.setAttribute("role","status");status.textContent="尚未读取日程";
  error.setAttribute("role","alert");error.hidden=true;next.hidden=true;actions.className="form-actions";
  fields(form);const save=document.createElement("button"),toggle=document.createElement("button"),refresh=document.createElement("button");save.type="submit";toggle.type=refresh.type="button";save.textContent="保存日程";refresh.textContent="刷新日程";toggle.hidden=true;
  actions.append(save,toggle,refresh);form.append(actions);panel.append(summary,status,next,form,error);
  let current=null,busy=false,loaded=false,creationError="";
  const labels={unconfigured:"尚未启用",active:"巡检已启用",paused:"巡检已暂停",expired:"日程已到期",completed:"日程已结束",unavailable:"巡检服务不可用"};
  const operation=(payload)=>taskId?transport.taskOperation(taskId,"supervision",payload):transport.serviceOperation("supervision",payload);
  async function update(payload={}){
    if(busy)return;busy=true;error.hidden=true;form.setAttribute("aria-busy","true");for(const control of form.querySelectorAll("input,button"))control.disabled=true;
    try{
      current=await operation(payload);loaded=true;status.textContent=labels[current.status]||current.status;
      for(const key of ["cron","timezone","provider"])if(current[key])form.elements.namedItem(key).value=current[key];
      toggle.hidden=!["active","paused"].includes(current.status);toggle.textContent=current.status==="paused"?"恢复巡检":"暂停巡检";
      const date=current.next_run_at?new Date(current.next_run_at):null;next.hidden=!date||Number.isNaN(date.valueOf());
      if(!next.hidden){next.dateTime=date.toISOString();next.textContent=`下次巡检 ${date.toLocaleString(document.documentElement.lang,{timeZone:current.timezone})}`;next.title=current.timezone;}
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
