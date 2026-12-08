import {workspaceTabs,executionDashboard} from "./workspace-ui.js";
import {browserPanel} from "./browser-ui.js";
import {retentionCreation,retentionPanel} from "./retention-ui.js";
import { setupAgentCreation, agentPanel, uploadFiles, roleFields, automaticRecoveryPending } from "./agent-ui.js";
import { createTransport, createRefreshQueue } from "./transport.js";
import { initializeLayout, initializeTheme } from "./layout.js";
import {supervisionPanel,supervisionCreation} from "./supervision-ui.js";
import { initializeOverview, legacyPanel } from "./overview-ui.js";
import { moduleHistory } from "./log-ui.js";
import {taskManagement,initializeArchives} from "./task-management-ui.js";
import { initializeSettings } from "./settings-ui.js";
import { initializeLocalization } from "./localization.js";

initializeLocalization();

const taskList = document.querySelector("#task-list");
const detail = document.querySelector("#task-detail");
const template = document.querySelector("#log-panel");
const notice = document.querySelector("#notice");
const views = new Map();
const taskButtons = [];
const layoutRoot = document.querySelector(".workspace");
const layoutButton = document.querySelector("#layout-toggle");
initializeLayout({ root: layoutRoot, button: layoutButton });
initializeTheme(document.documentElement, document.querySelector("#theme-toggle"));
const search = document.querySelector("#task-search");
const filterTasks = () => { for (const button of taskButtons) button.hidden = !button.getAttribute("aria-label").toLocaleLowerCase().includes(search.value.trim().toLocaleLowerCase()); };
search.addEventListener("input", filterTasks);
const statuses = { Pending: "待运行", Running: "运行中", Pausing: "暂停中", Paused: "已暂停", Stopping: "停止中", Stopped: "已停止", Interrupted: "运行中断", Succeeded: "命令执行完成", Failed: "失败" };
let transport;

function setStatus(node, state, detail = "") {
  const label = state === "Succeeded" && node.dataset.kind === "agent" ? "审查已接收" : statuses[state] ?? state;
  const description = detail ? `${label} · ${detail}` : label;
  node.dataset.state = state;
  node.setAttribute("aria-label", description);
  node.title = description;
  node.textContent = state === "Succeeded" ? label : description;
}

function updateRunningTasks(tasks){
  const root=document.querySelector('#running-tasks');const running=tasks.filter(task=>['Running','Pausing','Stopping'].includes(task.status));
  root.hidden=!running.length;
  const key=JSON.stringify(running.map(task=>[task.id,task.name,task.status]));if(root.dataset.snapshot===key)return;root.dataset.snapshot=key;
  const title=document.createElement('span');title.textContent='正在运行';root.replaceChildren(title);
  for(const task of running){const button=document.createElement('button');button.type='button';button.textContent=task.name;button.dataset.userContent='';button.setAttribute('aria-label',`查看运行任务：${task.name}`);button.addEventListener('click',()=>{taskButtons.find(item=>item.dataset.taskId===task.id)?.click();views.get(task.id)?.workspace.choose('activity');});root.append(button);}
}

function emptyState(text) {
  const state = document.createElement("p");
  state.className = "empty-state";
  state.textContent = text;
  return state;
}

function report(error) {
  notice.textContent = String(error);
  notice.hidden = false;
}

function logStreams(panel) {
  return Object.fromEntries(["stdout", "stderr"].map((name) => [
    name, { node: panel.querySelector("." + name), decoder: new TextDecoder() },
  ]));
}

function applyUpdate(update) {
  const view = views.get(update.task_id)?.modules.get(update.module_id);
  if (!view) return;
  if (update.kind === "started") {
    view.run.disabled = true;
    setStatus(view.status, "Running");
    delete view.panel.dataset.hasOutput;
    for (const stream of Object.values(view.streams)) {
      stream.node.textContent = "";
      stream.decoder = new TextDecoder();
    }
  } else if (update.kind === "output") {
    if (view.diskLogs) return;
    const stream = view.streams[update.stream];
    if (update.bytes.length) view.panel.dataset.hasOutput = "true";
    stream.node.append(stream.decoder.decode(Uint8Array.from(update.bytes), { stream: true }));
    views.get(update.task_id)?.dashboard.output(stream.node.textContent,`${update.module_id}:${update.stream}`);
    if (view.follow.checked) stream.node.scrollTop = stream.node.scrollHeight;
  } else if (update.kind === "finished") {
    for (const stream of Object.values(view.streams)) {
      stream.node.append(stream.decoder.decode());
    }
    setStatus(view.status, update.success ? "Succeeded" : "Failed", update.detail);
    view.run.disabled = false;
    void refreshTasks().catch(report);
  }
}

function addTask(task, transport) {
  const page = document.createElement("section");
  page.dataset.taskId = task.id;
  page.className = "task-page";
  const toolbar = document.createElement("header");
  toolbar.className = "task-toolbar";
  const heading = document.createElement("h1");
  heading.className = "task-heading";
  heading.textContent = task.name;
  const titleGroup=document.createElement("div");titleGroup.className="task-title-group";
  const meta=document.createElement("p");meta.className="task-meta";meta.dataset.userContent="";meta.textContent=`${task.id} / ${task.kind === "agent" ? "AI" : task.kind === "legacy" ? "Legacy" : "Command"}`;
  titleGroup.append(heading,meta);toolbar.append(titleGroup);
  const taskStatus = document.createElement("span");
  taskStatus.className = "status task-status";
  taskStatus.dataset.kind = task.kind || "command";
  setStatus(taskStatus, task.status);
  const actions = document.createElement("div");
  actions.className = "task-actions";
  actions.append(taskStatus);
  const controls = new Map();
  for (const [action, label] of [["start", "运行任务"], ["resume", "恢复任务"], ["pause", "在模块结束后暂停"], ["stop", "停止当前命令"]]) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.dataset.action = action;
    button.addEventListener("click", async () => {
      button.disabled = true;
      try { await transport.taskAction(task.id, action); await refreshTasks(); }
      catch (error) { report(error); }
      finally { button.disabled = false; }
    });
    controls.set(action, button);
    actions.append(button);
  }
  toolbar.append(actions);
  page.append(toolbar);
  const agent = task.kind === "agent" ? agentPanel(task, transport, refreshTasks, report) : null;
  if (agent) {page.dataset.agentTaskId=task.id;agent.removeAttribute("data-agent-task-id");page.append(agent);}
  if (task.kind === "legacy") page.append(legacyPanel(task,transport,report));
  const supervision=supervisionPanel(transport,task.id),retention=retentionPanel(transport,task.id);page.append(supervision,retention);
  const modules = new Map();
  for (const module of task.modules) {
    const panel = template.content.firstElementChild.cloneNode(true);
    if(module.persistent)panel.append(moduleHistory(task.id,module.id,transport,report));
    panel.dataset.taskId = task.id;
    panel.dataset.moduleId = module.id;
    panel.setAttribute("role", "region");
    panel.setAttribute("aria-label", module.name);
    panel.querySelector(".module-title").textContent = module.name;
    const status = panel.querySelector(".status");
    setStatus(status, module.status, module.detail);
    const run = panel.querySelector(".run");
    run.hidden = !module.runnable;
    run.disabled = ["Running", "Pausing", "Stopping"].includes(task.status);
    run.setAttribute("aria-label", `运行模块：${module.name}`);
    run.addEventListener("click", async () => {
      notice.hidden = true;
      run.disabled = true;
      try {
        await transport.startModule(task.id, module.id);
      } catch (error) {
        run.disabled = false;
        report(error);
      }
    });
    modules.set(module.id, { panel, status, run, diskLogs: Boolean(module.persistent), attempt: module.attempt ?? 0, follow: panel.querySelector("input"), streams: logStreams(panel) });
    page.append(panel);
  }
  if (!task.modules.length) page.append(emptyState("暂无模块"));
  const management=taskManagement(task,transport,refreshTasks,async()=>{await refreshTasks();document.querySelector("#archives").click();});page.append(management);
  if(task.kind!=="agent"&&task.kind!=="legacy")page.append(browserPanel(task,transport));
  const dashboard=executionDashboard(task);dashboard.panel.hidden=task.kind==="legacy";page.insertBefore(dashboard.panel,page.querySelector('.panel'));
  const workspace=workspaceTabs(page,task);
  views.set(task.id, { page, modules, taskStatus, controls, agent, supervision, management, workspace, dashboard });

  const button = document.createElement("button");
  button.type = "button";
  button.className = "task-button";
  button.dataset.taskId = task.id;
  button.setAttribute("aria-label", task.name);
  button.setAttribute("aria-pressed", "false");
  const itemBody=document.createElement("span");itemBody.className="task-item-body";
  const name = document.createElement("span");
  name.className = "task-name";
  name.textContent = task.name;
  const status = document.createElement("span");
  status.className = "status-indicator";
  status.id = `task-state-${taskButtons.length}`;
  button.setAttribute("aria-describedby", status.id);
  status.dataset.state = task.status;
  status.setAttribute("role", "img");
  status.setAttribute("aria-label", statuses[task.status] ?? task.status);
  status.title = statuses[task.status] ?? task.status;
  const stateText=document.createElement("span");stateText.className="task-state-text";stateText.textContent=statuses[task.status]??task.status;
  itemBody.append(name,stateText);button.append(itemBody,status);
  button.addEventListener("click", () => {
    for (const item of taskButtons) item.setAttribute("aria-pressed", String(item === button));
    detail.replaceChildren(views.get(task.id).page);
    document.querySelector("#overview").setAttribute("aria-pressed","false");document.querySelector("#archives").setAttribute("aria-pressed","false");
    document.title = `${task.name} · Auto Monitor`;
    for (const module of task.modules) void restoreLogs(task.id, module.id).catch(report);
    for (const view of modules.values()) {
      if (view.follow.checked) {
        for (const stream of Object.values(view.streams)) stream.node.scrollTop = stream.node.scrollHeight;
      }
    }
  });
  taskButtons.push(button);
  filterTasks();
  taskList.append(button);
  document.querySelector("#task-count").textContent = `${taskButtons.length} 个任务`;
  updateTask(task);
}

async function restoreLogs(taskId, moduleId) {
  const logs = await transport.moduleLogs(taskId, moduleId);
  const view = views.get(taskId)?.modules.get(moduleId);
  if (!view || !logs.persistent || logs.attempt < view.attempt) return;
  view.attempt = logs.attempt;
  view.diskLogs = true;
  if (logs.stdout.length || logs.stderr.length) view.panel.dataset.hasOutput = "true";
  else delete view.panel.dataset.hasOutput;
  for (const name of ["stdout", "stderr"]) {
    // Disk is the authoritative snapshot; replacing avoids duplicate SSE chunks.
    const text = new TextDecoder().decode(Uint8Array.from(logs[name]));
    const node = view.streams[name].node;
    const scrollTop = node.scrollTop;
    if (node.textContent !== text) {node.textContent = text;views.get(taskId)?.dashboard.output(text,`${moduleId}:${name}`);}
    node.scrollTop = view.follow.checked ? node.scrollHeight : scrollTop;
    view.streams[name].decoder = new TextDecoder();
    if (text) view.panel.dataset.hasOutput = "true";
  }
  if (logs.truncated) view.panel.title = "显示最近 256 KiB，可在历史日志中查看保留内容";
}

function updateTask(task) {
  const view = views.get(task.id);
  if (!view) return;
  view.agent?.update(task);view.management?.update(task);view.dashboard?.update(task);
  const active = ["Running", "Pausing", "Stopping"].includes(task.status);
  const autoWaiting=automaticRecoveryPending(task);
  const runnable = task.modules.some((module) => module.runnable);
  setStatus(view.taskStatus, task.status);
  view.controls.get("start").hidden = active || !runnable || task.status === "Succeeded" || ["Paused", "Stopped", "Interrupted"].includes(task.status);
  view.controls.get("resume").hidden = active || !runnable || !["Paused", "Stopped", "Interrupted"].includes(task.status);
  view.controls.get("pause").hidden = !(active||autoWaiting) || ["Pausing", "Stopping"].includes(task.status);
  view.controls.get("stop").hidden = !(active||autoWaiting) || task.status === "Stopping";
  view.controls.get("pause").textContent=autoWaiting?"暂停自动恢复":"在模块结束后暂停";
  view.controls.get("stop").textContent=autoWaiting?"停止自动恢复":"停止当前命令";
  const indicator = taskButtons.find((button) => button.dataset.taskId === task.id)?.querySelector(".status-indicator");
  if (indicator) {
    const taskButton=indicator.closest('.task-button');taskButton.dataset.taskState=task.status;taskButton.querySelector('.task-state-text').textContent=statuses[task.status]??task.status;
    indicator.dataset.state = task.status;
    indicator.setAttribute("aria-label", statuses[task.status] ?? task.status);
    indicator.title = statuses[task.status] ?? task.status;
  }
  for (const module of task.modules) {
    const panel = view.modules.get(module.id);
    if (!panel) continue;
    setStatus(panel.status, module.status, module.detail);
    panel.run.disabled = active;
    panel.attempt = Math.max(panel.attempt, module.attempt ?? 0);
  }
}

const refreshTasks = createRefreshQueue(async () => {
  const tasks = await transport.listTasks();
  updateRunningTasks(tasks);
  for (let index=taskButtons.length-1; index>=0; index--) {
    const button=taskButtons[index];
    if (!tasks.some((task)=>task.id===button.dataset.taskId)) {
      const selected=button.getAttribute("aria-pressed")==="true";
      for(const browser of views.get(button.dataset.taskId)?.page.querySelectorAll('.browser-panel')||[])browser.dispose?.();views.get(button.dataset.taskId)?.dashboard.dispose();views.delete(button.dataset.taskId);button.remove();taskButtons.splice(index,1);
      if (selected) { if(taskButtons.length) taskButtons[0].click();else detail.replaceChildren(welcomeState()); }
    }
  }
  document.querySelector("#task-count").textContent=`${tasks.length} 个任务`;
  for (const task of tasks) {
    if (!views.has(task.id)) addTask(task, transport);
    else updateTask(task);
  }
  // Periodic disk snapshots also recover from a missed/disconnected event stream.
  const selected = taskButtons.find((button) => button.getAttribute("aria-pressed") === "true")?.dataset.taskId;
  const task = tasks.find((task) => task.id === selected);
  if (task) await Promise.all(task.modules.map((module) => restoreLogs(task.id, module.id)));
});

function initializeCreation() {
  const dialog = document.querySelector("#create-dialog");
  const form = document.querySelector("#create-form");
  const fields = document.querySelector("#module-fields");
  const errorNode = document.querySelector("#create-error");
  const addModule = () => {
    const field = document.querySelector("#module-fields-template").content.firstElementChild.cloneNode(true);
    field.querySelector(".remove-module").addEventListener("click", () => { if (fields.children.length > 1) field.remove(); });
    fields.append(field);
  };
  roleFields(form.querySelector("#role-fields"), true);
  const agentCreation = setupAgentCreation(form, fields, document.querySelector("#add-module"), transport);
  const supervision=supervisionCreation(form);
  const retention=retentionCreation(form);
  document.querySelector("#create-task").addEventListener("click", () => {
    delete form.dataset.legacyTaskId; form.reset(); supervision.reset(); retention.reset(); fields.replaceChildren(); addModule(); void agentCreation.reset(); errorNode.hidden = true; dialog.showModal();
  });
  document.querySelector("#add-module").addEventListener("click", addModule);
  document.querySelector('#open-project').addEventListener('click',()=>{document.querySelector('#create-task').click();const mode=form.elements.namedItem('task-kind');mode.value='agent';mode.dispatchEvent(new Event('change'));form.querySelector('.choose-project-directory').click();});
  document.querySelector("#cancel-create").addEventListener("click", () => dialog.close());
  form.addEventListener('invalid',event=>{
    for(let section=event.target.closest('details');section;section=section.parentElement.closest('details'))section.open=true;
  },true);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    errorNode.hidden = true;
    const submit = form.querySelector('[type="submit"]');
    submit.disabled = true;
    try {
      const agent = await agentCreation.input();
      const modules = agent ? [] : [...fields.children].map((field) => {
        const value = (name) => field.querySelector(`[name="${name}"]`).value;
        const args = JSON.parse(value("args"));
        if (!Array.isArray(args) || args.some((arg) => typeof arg !== "string")) throw new Error("参数必须是字符串 JSON 数组");
        return { name: value("module-name"), program: value("program"), cwd: value("cwd"), args };
      });
      const attachments = agent ? await uploadFiles([...form.elements.namedItem("requirement-files").files], transport) : [];
      const name=form.elements.namedItem('name').value.trim()||(agent?agent.requirement.trim().split('\n')[0].slice(0,80):'');
      const input={ name, modules, supervision:supervision.input(),retention:retention.input(), ...(agent ? { agent, attachments } : {}) };
      const task = form.dataset.legacyTaskId ? await transport.serviceOperation("legacy-continue",{task_id:form.dataset.legacyTaskId,input}) : await transport.createTask(input);
      await refreshTasks();
      taskButtons.find((button) => button.dataset.taskId === task.id)?.click();
      dialog.close();
      if(task.supervision_error){const view=views.get(task.id);view?.workspace.openSettings(view.supervision);view?.supervision.showCreationFailure(task.supervision_error);}
    } catch (error) { errorNode.textContent = String(error); errorNode.hidden = false; }
    finally { submit.disabled = false; }
  });
}

function welcomeState() {
  const welcome = document.createElement("section");
  welcome.className = "welcome";
  const mark = document.createElement("span");
  mark.className = "welcome-mark";
  mark.setAttribute("aria-hidden", "true");
  mark.textContent = ">_";
  const title = document.createElement("h1");
  title.textContent = "开始一个任务";
  const action = document.createElement("button");
  action.type = "button";
  action.textContent = "新建命令任务";
  action.addEventListener("click", () => document.querySelector("#create-task").click());
  const actions=document.createElement("div");actions.className="welcome-actions";
  const ai=document.createElement("button");ai.type="button";ai.textContent="新建开发任务";
  ai.addEventListener("click",()=>{document.querySelector("#create-task").click();const kind=document.querySelector('[name="task-kind"]');kind.value="agent";kind.dispatchEvent(new Event("change"));});
  actions.append(ai,action);welcome.append(mark,title,actions);
  return welcome;
}

async function initialize() {
  transport = createTransport();
  initializeSettings(transport, report);
  initializeArchives(transport,refreshTasks,(id)=>taskButtons.find(button=>button.dataset.taskId===id)?.click());
  initializeOverview(transport,(id)=>taskButtons.find((button)=>button.dataset.taskId===id)?.click(),report);
  const legacyDialog=document.querySelector("#legacy-dialog");
  document.querySelector("#import-legacy").addEventListener("click",()=>{document.querySelector("#settings-dialog").close();legacyDialog.showModal();});
  document.querySelector("#cancel-legacy").addEventListener("click",()=>legacyDialog.close());
  document.querySelector("#legacy-form").addEventListener("submit",async(event)=>{
    event.preventDefault();const form=event.currentTarget;const button=form.querySelector('[type="submit"]');button.disabled=true;
    try {const result=await transport.serviceOperation("legacy-import",{path:form.elements.namedItem("path").value});await refreshTasks();taskButtons.find((button)=>button.dataset.taskId===result.id)?.click();legacyDialog.close();}
    catch(error){const node=document.querySelector("#legacy-error");node.textContent=String(error);node.hidden=false;}
    finally{button.disabled=false;}
  });
  // Native persistent sessions recover logs through bounded snapshots. Legacy
  // sessions still use the raw event channel when there is no disk log.
  const unsubscribe = await transport.onModuleUpdate((update) => {
    applyUpdate(update);
  });
  window.addEventListener("pagehide", () => { void unsubscribe(); }, { once: true });
  const tasks = await transport.listTasks();
  for (const task of tasks) addTask(task, transport);
  updateRunningTasks(tasks);
  if (taskButtons.length) (taskButtons.find(button=>tasks.find(task=>task.id===button.dataset.taskId)?.status==="Running")||taskButtons[0]).click();
  else detail.replaceChildren(welcomeState());
  initializeCreation();
  document.addEventListener("keydown", (event) => {
    if(event.defaultPrevented||event.isComposing||event.keyCode===229)return;
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter" && !document.querySelector("dialog[open]")) {
      const run=detail.querySelector('.task-actions button[data-action="start"]:not([hidden]),.task-actions button[data-action="resume"]:not([hidden])');
      if(run&&!run.disabled){event.preventDefault();run.click();}
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (!document.querySelector("#create-dialog").open) document.querySelector("#create-task").click();
    }
  });
  const timer = setInterval(() => { void refreshTasks().catch(report); }, 1000);
  window.addEventListener("pagehide", () => clearInterval(timer), { once: true });
  if(transport.desktopReady){
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    await transport.desktopReady();
  }
}

initialize().catch((error) => {
  detail.textContent = "";
  report(error);
});
