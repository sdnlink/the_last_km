export function initializeOverview(transport, chooseTask, report) {
  const button = document.querySelector("#overview");
  button.addEventListener("click", async () => {
    try {
      const data = await transport.serviceOperation("overview");
      const page = document.createElement("section"); page.className = "task-page";
      const heading = document.createElement("h1"); heading.textContent = "概览";
      const summary = document.createElement("p");
      const accepted = data.tasks.flatMap((task) => task.workflow?.deliveries || []).filter((row) => row.kind === "accepted");
      summary.textContent = `${data.tasks.length} 个任务 · ${data.active} 个运行中 · ${accepted.length} 项已验收交付`;
      const table = document.createElement("table"); table.className = "overview-table";
      const thead = document.createElement("thead"); const header = document.createElement("tr");
      for (const title of ["任务", "状态", "已验收交付", "累计用量"]) { const cell = document.createElement("th"); cell.scope = "col"; cell.textContent = title; header.append(cell); }
      thead.append(header); const body = document.createElement("tbody");
      for (const task of data.tasks) {
        const row = document.createElement("tr"); const name = document.createElement("td"); const link = document.createElement("button");
        link.dataset.userContent=""; link.textContent = task.name; link.addEventListener("click", () => chooseTask(task.id)); name.append(link); row.append(name);
        const total = task.workflow?.deliveries.filter((value) => value.kind === "accepted").length;
        for (const text of [task.status, total == null ? "—" : String(total), task.workflow ? `${task.workflow.calls} 次 · ${Math.round(task.workflow.elapsed_seconds)} 秒` : "—"]) {
          const cell = document.createElement("td"); cell.textContent = text; row.append(cell);
        }
        body.append(row);
      }
      table.append(thead, body); page.append(heading, summary, table);
      const resources=document.createElement("button");resources.type="button";resources.textContent="资源使用";
      const resourceValue=document.createElement("p");resourceValue.setAttribute("role","status");
      resources.addEventListener("click",async()=>{try{const data=await transport.serviceOperation("resources"); const mb=(n)=>n==null?"未采集":`${(n/1048576).toFixed(1)} MB`; resourceValue.textContent=`进程内存 ${mb(data.process_rss_bytes)} · 执行数据 ${mb(data.data_bytes)} · 系统可用内存 ${mb(data.system_memory?.MemAvailable)}`;}catch(error){report(error);}});
      page.append(resources,resourceValue);
      document.querySelector("#task-detail").replaceChildren(page);
      for (const task of document.querySelectorAll(".task-button")) task.setAttribute("aria-pressed", "false");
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
  panel.append(heading, body, continueTask);
  void transport.taskOperation(task.id, "detail").then((value) => {
    body.textContent = JSON.stringify({ original_status: value.original_status, requirement: value.requirement, accepted: value.state.function_tasks?.accepted, usage: value.state.usage, evidence:value.evidence, linked_deliveries:value.linked_deliveries, origin: value.origin }, null, 2);
  }).catch(report);
  return panel;
}
