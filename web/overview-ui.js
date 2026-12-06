import {historyPanel} from "./history-ui.js";
import {supervisionPanel} from "./supervision-ui.js";
export function initializeOverview(transport, chooseTask, report) {
  const button = document.querySelector("#overview");
  button.addEventListener("click", async () => {
    try {
      const data = await transport.serviceOperation("overview");
      const page = document.createElement("section"); page.className = "task-page";
      const heading=document.createElement("header");heading.className="overview-heading";
      const title=document.createElement("h1");title.textContent="概览";
      const summary=document.createElement("p");
      const accepted=data.tasks.flatMap((task)=>task.workflow?.deliveries||[]).filter((row)=>row.kind==="accepted");
      summary.textContent=`${data.tasks.length} 个任务 · ${data.active} 个运行中 · ${accepted.length} 项已验收交付`;
      heading.append(title,summary);
      const metrics=document.createElement("div");metrics.className="overview-metrics";
      const waiting=data.tasks.filter((task)=>task.workflow?.recovery_wait?.status==="waiting"&&!['Paused','Stopped','Succeeded'].includes(task.status)).length;
      for(const [label,value] of [["全部任务",data.tasks.length],["运行中",data.active],["等待恢复条件",waiting],["已验收交付",accepted.length]]){const card=document.createElement("dl"),term=document.createElement("dt"),count=document.createElement("dd");card.className="metric";term.textContent=label;count.textContent=String(value);card.append(term,count);metrics.append(card);}
      const shell=document.createElement("div");shell.className="table-shell";
      const table=document.createElement("table");table.className="overview-table";
      const thead=document.createElement("thead"),header=document.createElement("tr");
      for(const label of ["任务","状态","已验收交付","累计用量"]){const cell=document.createElement("th");cell.scope="col";cell.textContent=label;header.append(cell);}thead.append(header);
      const body=document.createElement("tbody");
      const states={Pending:"待运行",Running:"运行中",Pausing:"暂停中",Paused:"已暂停",Stopping:"停止中",Stopped:"已停止",Interrupted:"运行中断",Succeeded:"已完成",Failed:"失败"};
      for(const task of data.tasks){
        const row=document.createElement("tr"),name=document.createElement("td"),link=document.createElement("button");
        link.dataset.userContent="";link.textContent=task.name;link.addEventListener("click",()=>chooseTask(task.id));name.append(link);row.append(name);
        const state=document.createElement("td"),badge=document.createElement("span");badge.className="status";badge.dataset.state=task.status;badge.textContent=states[task.status]||task.status;state.append(badge);row.append(state);
        const total=task.workflow?.deliveries.filter((value)=>value.kind==="accepted").length;
        for(const text of [total==null?"—":String(total),task.workflow?`${task.workflow.calls} 次 · ${Math.round(task.workflow.elapsed_seconds)} 秒`:"—"]){const cell=document.createElement("td");cell.textContent=text;row.append(cell);}body.append(row);
      }
      if(!data.tasks.length){const row=document.createElement("tr"),cell=document.createElement("td");cell.colSpan=4;cell.className="empty-state";cell.textContent="暂无任务";row.append(cell);body.append(row);}
      table.append(thead,body);shell.append(table);page.append(heading,metrics,supervisionPanel(transport),shell);
      const resources=document.createElement("button");resources.type="button";resources.textContent="资源使用";
      const resourceValue=document.createElement("p");resourceValue.setAttribute("role","status");
      resources.addEventListener("click",async()=>{try{const data=await transport.serviceOperation("resources"); const mb=(n)=>n==null?"未采集":`${(n/1048576).toFixed(1)} MB`; resourceValue.textContent=`进程内存 ${mb(data.process_rss_bytes)} · 执行数据 ${mb(data.data_bytes)} · 系统可用内存 ${mb(data.system_memory?.MemAvailable)}`;}catch(error){report(error);}});
      page.append(resources,resourceValue);
      document.querySelector("#task-detail").replaceChildren(page);
      for (const task of document.querySelectorAll(".task-button")) task.setAttribute("aria-pressed", "false");
      button.setAttribute("aria-pressed","true");document.querySelector("#archives").setAttribute("aria-pressed","false");
      document.title = "概览 · Auto Monitor";
    } catch (error) { report(error); }
  });
}

export function legacyPanel(task, transport, report) {
  const panel = document.createElement("section"); panel.className = "agent-progress";
  const heading = document.createElement("h2"); heading.textContent = "旧版任务记录";
  const body = document.createElement("pre"); body.className = "workflow-detail";
  const continueTask = document.createElement("button"); continueTask.textContent = "配置原生续接任务";
  continueTask.addEventListener("click", () => {
    document.querySelector("#create-task").click();
    const form = document.querySelector("#create-form"); const kind = form.elements.namedItem("task-kind");
    kind.value = "agent"; kind.dispatchEvent(new Event("change"));
    form.dataset.legacyTaskId = task.id;
    form.elements.namedItem("name").value = `${task.name} · 原生续接`;
    form.elements.namedItem("requirement").value = "核对历史候选与当前工作区，保留已交付行为，续接剩余要求。";
  });
  panel.append(heading, body, continueTask,historyPanel(task,transport));
  void transport.taskOperation(task.id, "detail").then((value) => {
    body.textContent = JSON.stringify({ original_status: value.original_status, requirement: value.requirement, accepted: value.state.function_tasks?.accepted, usage: value.state.usage, evidence:value.evidence, linked_deliveries:value.linked_deliveries, origin: value.origin }, null, 2);
  }).catch(report);
  return panel;
}
