// AM-CONTRACT POINTER_RUNNING: 接收任务快照，复用运行入口；鼠标菜单传入事件坐标，键盘按按钮定位，保留状态刷新与原操作。MENU2 MENU3
// AM-CONTRACT POINTER_POSITION: 接收视口坐标x/y；菜单已打开时按实测宽高限制在视口8px内并写入left/top，不改变菜单内容和焦点。MENU2
// AM-CONTRACT POINTER_OPEN: 接收任务编号、触发按钮及可选鼠标事件；鼠标锚点clientX+4/clientY，键盘锚点按钮right+4/top；显示及当前轮次目录完成后限位，保留请求失败与迟到隔离。MENU2 MENU3
// AM-CONTRACT POINTER_TASK: 接收任务及传输接口；移除重复任务操作按钮，保留全部处理器和右键/键盘入口，鼠标事件传入定位；不改变任务数据和权限。MENU1 MENU2 MENU3
// AM-CONTRACT APP_DISMISS: 输入沿冻结签名，约束：导入initializeDialogDismiss并在应用启动注册一次。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
// AM-CONTRACT CHAT_MENU: 输入沿冻结签名，职责：移除报告修正菜单项；原运行/暂停/停止和会话管理菜单保留；popover以trigger右边缘对齐并限制窗口范围。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_CREATE: 输入沿冻结签名，职责：顶部仅显示右对齐菜单，保留不可见控制对象供菜单复用；报告修正事件改为打开AI输入，停用人工JSON编辑入口。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_UPDATE: 输入沿冻结签名，职责：后台更新不再自动打开设置或替换对话，任务按钮仍正常刷新；顶部隐藏控制组的状态继续服务任务菜单。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT FEED_MENU: 接收既有任务DOM与接口，执行区单一消息流，程序左侧人工右侧，会话管理经任务操作popover；保留草稿、错误、取消和原持久化协议。验收FEED1、FEED2
// AM-CONTRACT NAV_ROUTE: 可见任务停止时按状态、调用和原因去重，切回任务工作区打开原监控面板并聚焦；后台不抢页，运行清除停止键，刷新不重复跳转。输入task，输出原页面导航，不执行恢复或AI调用。验收NAV1、NAV2
// AM-CONTRACT ER12: 输入沿既有任务和候选绑定，监听monitor的固定open-recovery-setting事件，打开已有运行与资源或角色配置，关闭AI遮挡并聚焦实际表单。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT CHAT_REPLAN: CHAT_LAYOUT1 CHAT_LAYOUT2 CHAT_LAYOUT3 恢复按钮提供 openEditor(host) 方法，复用原表单创建与提交逻辑；内嵌时 host 挂载 form 并用隐藏代替销毁保留草稿，成功仍沿原恢复事务。 输入由所属任务限定，错误在原界面显示，保留草稿和原版本校验。
// AM-CONTRACT CHAT_PAGE: CHAT_LAYOUT1 CHAT_LAYOUT2 CHAT_LAYOUT3 离开当前页面时通知聊天停止可见轮询；进入新页恢复所属对话可见状态。 输入由所属任务限定，错误在原界面显示，保留草稿和原版本校验。
// AM-CONTRACT CHAT_UPDATE_VIEW: CHAT_LAYOUT1 CHAT_LAYOUT2 CHAT_LAYOUT3 更新状态并保持所有原生agent的对话入口可见，状态变化处理交给对话组件。 输入由所属任务限定，错误在原界面显示，保留草稿和原版本校验。
// AM-CONTRACT CHAT_ADD_VIEW: CHAT_LAYOUT1 CHAT_LAYOUT2 CHAT_LAYOUT3 创建聊天和布局，回调将报告修正及重规划嵌入左侧；所有原任务操作继续复用。 输入由所属任务限定，错误在原界面显示，保留草稿和原版本校验。
// AM-CONTRACT CONTEXT1: 右键菜单复用受控任务操作和目录入口，异步响应隔离；方案入口打开真实子页，不改变审批或删除权限。验收UI4
// AM-CONTRACT MENU1: closeTaskMenu、syncTaskMenu和showTaskDirectories管理菜单打开轮次、当前权限和焦点；updateTask在后台任务同样同步菜单；轮询不重建菜单，关闭后的目录结果不得覆盖新菜单。验收MENU1、MENU2、MENU3
// AM-CONTRACT WEB-CLEAN1: showTaskDirectories 沿任务控件的插入顺序登记按钮，保留各按钮的实际状态和操作。
// AM-CONTRACT RUI-02: 列表刷新先更新任务快照，再为已移除的当前任务选择一次去向。
// AM-CONTRACT REPLAN_TOOLBAR: 顶部click取views.get(taskId)?.chatLayout；openEditor(layout?.editor)后showEditor切任务区，已有host editor关闭保留，重开复用；无布局原弹窗。成功清理editor原逻辑，旧revision保持原服务端校验。 输入为所属任务已有DOM及状态，输出为单一操作入口和外层滚动。失败沿原错误与版本校验，保留会话与草稿。
import {workspaceTabs,executionDashboard,taskPhase} from "./workspace-ui.js";
import {browserPanel} from "./browser-ui.js";
import {retentionCreation,retentionPanel} from "./retention-ui.js";
import { setupAgentCreation, agentPanel, uploadFiles, roleFields, automaticRecoveryPending } from "./agent-ui.js";
import { createTransport, createRefreshQueue, createTaskPoller } from "./transport.js";
import { initializeLayout, initializeTheme, initializeDialogDismiss } from "./layout.js";
import {taskMonitorPanel,supervisionCreation,recoveryFollowupPanel,taskChatDialog,taskChatWorkspace} from "./supervision-ui.js";
import { initializeOverview, legacyPanel } from "./overview-ui.js";
import { moduleHistory } from "./log-ui.js";
import {taskManagement,initializeArchives} from "./task-management-ui.js";
import { initializeSettings } from "./settings-ui.js";
import { initializeLocalization } from "./localization.js";

initializeLocalization();
initializeDialogDismiss();

const taskList = document.querySelector("#task-list");
const detail = document.querySelector("#task-detail");
const toolbarSlot = document.querySelector("#task-toolbar-slot");
const template = document.querySelector("#log-panel");
const notice = document.querySelector("#notice");
const views = new Map();
const taskButtons = [];
const layoutRoot = document.querySelector(".workspace");
const layoutButton = document.querySelector("#layout-toggle");
initializeLayout({ root: layoutRoot, button: layoutButton });
initializeTheme(document.documentElement, document.querySelector("#theme-toggle"));
const search = document.querySelector("#task-search");
const taskFilter=document.querySelector('#task-filter'),taskSearchEmpty=document.querySelector('#task-search-empty');
// AM-CONTRACT UI-NAV: 任务搜索和状态筛选只改变摘要可见性，保留当前任务视图。
function filterTasks(){
 const query=search.value.trim().toLocaleLowerCase();let matches=0;
 for(const button of taskButtons){
  const {taskId,taskState}=button.dataset;
  const state=activeStates.has(taskState)?'active':taskState==='Succeeded'?'done':['Failed','Paused','Stopped','Interrupted'].includes(taskState)?'attention':'';
  button.hidden=Boolean((taskFilter.value&&state!==taskFilter.value)||!((taskId+' '+button.getAttribute('aria-label')).toLocaleLowerCase().includes(query)));
  if(!button.hidden)matches++;
 }
 taskSearchEmpty.hidden=matches>0||(!query&&!taskFilter.value);
}
search.addEventListener("input", filterTasks);
taskFilter.addEventListener('change',filterTasks);
const statuses = { Pending: "待运行", Running: "运行中", Pausing: "暂停中", Paused: "已暂停", Stopping: "停止中", Stopped: "已停止", Interrupted: "运行中断", Succeeded: "命令执行完成", Failed: "失败" };
let transport, taskPoller;
const activeStates = new Set(["Running", "Pausing", "Stopping"]);
const foreground = () => !document.hidden && (!transport?.nativeWindow || document.hasFocus());
const visible = (view) => foreground() && view.page.isConnected && detail.contains(view.page);

function showPage(page, toolbar) {
  for (const view of views.values()) view.chatLayout?.setVisible(false);
  if (toolbar) toolbarSlot.replaceChildren(toolbar);
  else toolbarSlot.replaceChildren();
  detail.replaceChildren(page);
  for (const view of views.values()) if (view.page === page) view.chatLayout?.setVisible(true);
}

document.addEventListener('visibilitychange', () => {
  for (const view of views.values()) view.chatLayout?.setVisible(!document.hidden && detail.contains(view.page));
});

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
  for(const task of running){const button=document.createElement('button');button.type='button';button.textContent=task.name;button.dataset.userContent='';button.setAttribute('aria-label',`查看运行任务：${task.name}`);button.setAttribute('aria-haspopup','menu');button.addEventListener('click',()=>{taskButtons.find(item=>item.dataset.taskId===task.id)?.click();views.get(task.id)?.workspace.choose('activity');});button.addEventListener('contextmenu',event=>{event.preventDefault();void showTaskDirectories(task.id,button,event);});button.addEventListener('keydown',event=>{if(event.key==='ContextMenu'||event.shiftKey&&event.key==='F10'){event.preventDefault();void showTaskDirectories(task.id,button);}});root.append(button);}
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

const taskDirectoryDialog = document.createElement("div");
taskDirectoryDialog.className = "workspace-menu task-context-menu";
taskDirectoryDialog.setAttribute("role", "menu");
taskDirectoryDialog.setAttribute("aria-label", "任务操作");
taskDirectoryDialog.setAttribute('popover','manual');
document.body.append(taskDirectoryDialog);
let directoryRequest=0,contextTrigger=null;
const contextActions=new Map();
function closeTaskMenu(restoreFocus=false) {
  if(!taskDirectoryDialog.matches(':popover-open'))return;
  ++directoryRequest;
  taskDirectoryDialog.hidePopover();
  if(restoreFocus)(contextTrigger?.isConnected?contextTrigger:taskButtons.find(button=>button.dataset.taskId===taskDirectoryDialog.dataset.taskId))?.focus();
}
function syncTaskMenu(taskId) {
  if(taskDirectoryDialog.dataset.taskId!==taskId||!taskDirectoryDialog.matches(':popover-open'))return;
  const focused=document.activeElement;
  for(const [button,source] of contextActions){
    button.hidden=source.hidden;button.disabled=source.disabled;
    if(button.textContent!==source.textContent)button.textContent=source.textContent;
  }
  if(taskDirectoryDialog.contains(focused)&&(focused.hidden||focused.disabled))taskDirectoryDialog.querySelector('[role="menuitem"]:not([hidden]):not(:disabled)')?.focus();
}
taskDirectoryDialog.addEventListener('keydown',event=>{
  if(!['ArrowDown','ArrowUp','Home','End'].includes(event.key)||event.isComposing)return;event.preventDefault();
  const buttons=[...taskDirectoryDialog.querySelectorAll('[role="menuitem"]:not([hidden]):not(:disabled)')],index=buttons.indexOf(document.activeElement);
  buttons[event.key==='Home'?0:event.key==='End'?buttons.length-1:(index+(event.key==='ArrowDown'?1:-1)+buttons.length)%buttons.length]?.focus();
});
document.addEventListener('pointerdown',event=>{if(!taskDirectoryDialog.contains(event.target))closeTaskMenu();},true);
document.addEventListener('keydown',event=>{if(event.key==='Escape'&&!event.isComposing&&taskDirectoryDialog.matches(':popover-open')){event.preventDefault();event.stopPropagation();closeTaskMenu(true);}},true);

function positionTaskMenu(x, y) {
  const {width,height}=taskDirectoryDialog.getBoundingClientRect();
  taskDirectoryDialog.style.left=`${Math.max(8,Math.min(x,innerWidth-width-8))}px`;
  taskDirectoryDialog.style.top=`${Math.max(8,Math.min(y,innerHeight-height-8))}px`;
}

async function showTaskDirectories(taskId, trigger, pointer = null) {
  closeTaskMenu();contextActions.clear();
  const ticket=++directoryRequest,view=views.get(taskId);contextTrigger=trigger;taskDirectoryDialog.dataset.taskId=taskId;
  view?.management.update(view.task,true);
  const content = document.createElement("div");
  content.setAttribute("aria-live", "polite");
  content.textContent = "正在读取任务目录";
  const actions=document.createElement('div'),error=document.createElement('p');error.setAttribute('role','alert');error.hidden=true;
  const add=(label,action,source)=>{const button=document.createElement('button');button.type='button';button.textContent=label;button.setAttribute('role','menuitem');button.tabIndex=-1;button.disabled=source?.disabled||false;button.hidden=source?.hidden||false;if(source)contextActions.set(button,source);button.addEventListener('click',()=>{closeTaskMenu();action();});actions.append(button);return button;};
  for(const button of [...(view?.controls.values()||[]),view?.confirmation,view?.replan].filter(Boolean))add(button.textContent,()=>button.click(),button);
  for(const button of view?.management.querySelectorAll(':scope>.management-actions>button')||[]){
    add(button.textContent,()=>{if(button.dataset.action==='delete'&&!confirm(`删除任务“${view.task.name}”？此操作不可撤销。`))return;button.click();},button);
  }
  if(view?.task.kind==='agent')add('会话管理',()=>{taskButtons.find(button=>button.dataset.taskId===taskId)?.click();view.chat.openSessions();});
  taskDirectoryDialog.replaceChildren(actions,content,error);
  const rect=trigger.getBoundingClientRect(),x=pointer?pointer.clientX+4:rect.right+4,y=pointer?pointer.clientY:rect.top;
  taskDirectoryDialog.showPopover();positionTaskMenu(x,y);actions.querySelector('button:not([hidden]):not(:disabled)')?.focus();
  try {
    const directories = await transport.taskOperation(taskId, "task-directory");
    if(ticket!==directoryRequest)return;
    content.replaceChildren();
    for (const [key, label] of [["project", "项目目录"], ["workspace", "任务工作副本"]]) {
      if (!directories[key]) continue;
      const row = document.createElement("div");
      const path = document.createElement("p");
      path.dataset.userContent = "";
      path.textContent = directories[key];
      const open = document.createElement("button");
      open.type = "button";
      open.textContent = "打开" + label;
      open.setAttribute('role','menuitem');open.tabIndex=-1;
      const error = document.createElement("p");
      error.setAttribute("role", "alert");
      error.hidden = true;
      open.addEventListener("click", async () => {
        open.disabled = true;
        error.hidden = true;
        try {
          await transport.taskOperation(taskId, "task-directory", { open: key });
          if (ticket===directoryRequest) closeTaskMenu();
        } catch (reason) {
          error.textContent = reason.message;
          error.hidden = false;
        } finally { open.disabled = false; }
      });
      row.append(open, path, error);
      content.append(row);
    }
    if (!content.children.length) content.textContent = "当前任务没有唯一的项目目录";
  } catch (error) {
    if(ticket===directoryRequest)content.textContent = error.message||String(error);
  } finally {
    if(ticket===directoryRequest)positionTaskMenu(x,y);
  }
}

function recoveryReplanButton(taskId) {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = "重新规划并继续";
  button.hidden = true;
  let editor = null;
  button.openEditor = host => {
    if (host && editor) { host.replaceChildren(editor); host.hidden = false; editor.setAttribute('open', ''); editor.querySelector('textarea').focus(); return; }
    const revision = views.get(taskId)?.task.workflow?.recovery_replan_revision;
    if (!revision) return;
    const dialog = document.createElement("dialog");
    dialog.className = "directory-picker replan-dialog";
    dialog.setAttribute("aria-label", "重新规划并继续");
    const form = document.createElement("form");
    const label = document.createElement("label");
    label.textContent = "给 Reviewer 的规划修正要求";
    const request = document.createElement("textarea");
    request.required = true;
    request.maxLength = 16000;
    label.append(request);
    const error = document.createElement("p");
    error.setAttribute("role", "alert");
    error.hidden = true;
    const actions = document.createElement("div");
    actions.className = "directory-actions";
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = "取消";
    cancel.addEventListener("click", () => dialog.close());
    const submit = document.createElement("button");
    submit.textContent = "保存并继续";
    actions.append(cancel, submit);
    form.append(label, error, actions);
    dialog.append(form);
    dialog.addEventListener("close", () => { if (host) host.hidden = true; else dialog.remove(); });
    form.addEventListener("submit", async event => {
      event.preventDefault();
      if (!request.value.trim()) {
        error.textContent = "请输入具体的规划修正要求";
        error.hidden = false;
        return;
      }
      request.disabled = submit.disabled = true;
      error.hidden = true;
      try {
        await transport.taskOperation(taskId, "replan-recovery", { revision, request: request.value });
      } catch (reason) {
        error.textContent = reason.message;
        error.hidden = false;
        request.disabled = submit.disabled = false;
        return;
      }
      dialog.close();
      editor = null;
      try { await transport.taskAction(taskId, "resume"); }
      catch (reason) { report("规划修正已保存。启动任务失败：" + reason.message); }
      await refreshTasks().catch(report);
    });
    if (host) { editor = dialog; host.replaceChildren(dialog); host.hidden = false; dialog.classList.add('inline-recovery'); dialog.setAttribute('open', ''); request.focus(); }
    else { document.body.append(dialog); dialog.showModal(); }
  };
  button.addEventListener("click", () => {
    const layout = views.get(taskId)?.chatLayout;
    button.openEditor(layout?.editor);
    layout?.showEditor();
  });
  return button;
}

function logStreams(panel) {
  return Object.fromEntries(["stdout", "stderr"].map((name) => [
    name, { node: panel.querySelector("." + name), decoder: new TextDecoder() },
  ]));
}

function applyUpdate(update) {
  if (update.kind === 'task_state_changed') { taskPoller?.request(); return; }
  const taskView = views.get(update.task_id);
  const view = taskView?.modules.get(update.module_id);
  if (!view) return;
  view.logRevision++;
  if (update.kind === "started") {
    if (visible(taskView)) {
      view.run.disabled = true;
      setStatus(view.status, "Running");
      delete view.panel.dataset.hasOutput;
    }
    for (const stream of Object.values(view.streams)) {
      stream.text = "";
      stream.decoder = new TextDecoder();
    }
    taskPoller?.request();
  } else if (update.kind === "output") {
    if (view.diskLogs) return;
    const stream = view.streams[update.stream];
    stream.text = ((stream.text || "") + stream.decoder.decode(Uint8Array.from(update.bytes), { stream: true })).slice(-262144);
  } else if (update.kind === "finished") {
    for (const stream of Object.values(view.streams)) {
      stream.text = ((stream.text || "") + stream.decoder.decode()).slice(-262144);
    }
    taskPoller?.request();
  }
}

function addTask(task, transport) {
  const page = document.createElement("section");
  page.dataset.taskId = task.id;
  page.className = "task-page";
  page.setAttribute("role", "region");
  page.setAttribute("aria-label", task.name);
  const toolbar = document.createElement("header");
  toolbar.className = "task-toolbar";
  const identity=document.createElement('div');identity.className='task-identity';
  const taskName=document.createElement('h1');taskName.textContent=task.name;taskName.dataset.userContent='';
  const taskNumber=document.createElement('span');taskNumber.textContent=task.id;taskNumber.dataset.userContent='';
  identity.append(taskName,taskNumber);toolbar.append(identity);
  const taskStatus = document.createElement("span");
  taskStatus.className = "status task-status";
  taskStatus.dataset.kind = task.kind || "command";
  setStatus(taskStatus, task.status);
  const actions = document.createElement("div");
  actions.className = "task-actions";
  identity.append(taskStatus);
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
  const followup = agent && !task.workflow?.directory_project ? recoveryFollowupPanel(task, transport, refreshTasks) : null;
  const supervision=taskMonitorPanel(task,transport,followup),retention=retentionPanel(transport,task.id);page.append(supervision,retention);
  const modules = new Map();
  for (const module of task.modules) {
    const panel = template.content.firstElementChild.cloneNode(true);
    if(agent)panel.querySelector('.stdout').closest('section').hidden=true;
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
    modules.set(module.id, { panel, status, run, diskLogs: Boolean(module.persistent), attempt: module.attempt ?? 0, logRevision: 0, logKey: null, logRequest: null, follow: panel.querySelector("input"), streams: logStreams(panel) });
    page.append(panel);
  }
  if (!task.modules.length) page.append(emptyState("暂无模块"));
  const management = taskManagement(task, transport, refreshTasks, async action => {
    if (action === "archive" && detail.contains(page)) document.querySelector("#archives").click();
    await refreshTasks().catch(report);
  }, report);
  page.append(management);
  supervision.addEventListener('open-report-correction',()=>views.get(task.id)?.chat.openChat());
  if(task.kind!=="agent"&&task.kind!=="legacy")page.append(browserPanel(task,transport));
  const dashboard=executionDashboard(task);dashboard.panel.hidden=task.kind==="legacy";page.insertBefore(dashboard.panel,page.querySelector('.panel'));page.append(dashboard.statistics);
  dashboard.panel.addEventListener('open-report-correction',()=>views.get(task.id)?.chat.openChat());
  const workspace=workspaceTabs(page,task);
  supervision.addEventListener('open-recovery-setting',event=>{
    const target=page.querySelector(`[data-settings-section="${event.detail==='roles'?'roles':'runtime'}"]`);
    if(target){chatLayout?.showEditor();workspace.openSettings(target);target.querySelector('input,select,button')?.focus();}
  });
  const confirmation=document.createElement("button");
  confirmation.type="button";
  confirmation.hidden=true;
  confirmation.addEventListener("click",()=>{
    workspace.choose("requirements");
    page.querySelector('.requirement-workspace')?.showApproval();
  });
  actions.prepend(confirmation);
  const replan = recoveryReplanButton(task.id);
  actions.prepend(replan);
  const chat = taskChatDialog(task, transport, () => views.get(task.id)?.chat.openChat(), () => { replan.openEditor(chatLayout.editor); chatLayout.showEditor(); });
  const chatButton = document.createElement('button');
  chatButton.type = 'button'; chatButton.textContent = 'AI 对话';
  chatButton.hidden = task.kind !== 'agent';
  chatButton.addEventListener('click', () => chat.openChat());
  chatButton.hidden = true;
  const controlsStore = document.createElement('div'); controlsStore.hidden = true;
  controlsStore.append(...controls.values(), confirmation, replan, chatButton); page.append(controlsStore);
  const chatLayout = task.kind === 'agent' ? taskChatWorkspace(page, chat, chatButton) : null;
  toolbar.addEventListener('click', event => { if (event.target.closest('[role=tab], .workspace-nav button')) chatLayout?.showEditor(); });
  views.set(task.id, { page, toolbar, modules, taskStatus, controls, agent, supervision, followup, management, workspace, dashboard, task, confirmation, replan, chat, chatButton, chatLayout });

  const button = document.createElement("button");
  button.type = "button";
  button.className = "task-button";
  button.setAttribute('aria-haspopup','menu');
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
  const phase=taskPhase(task);views.get(task.id).phase=phase;
  itemBody.append(name,stateText,phase.node);button.append(itemBody,status);
  button.addEventListener("contextmenu", event => {
    event.preventDefault();
    void showTaskDirectories(task.id, button, event);
  });
  button.addEventListener("keydown", event => {
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      event.preventDefault();
      void showTaskDirectories(task.id, button);
    }
  });
  button.addEventListener("click", () => {
    for (const item of taskButtons) item.setAttribute("aria-pressed", String(item === button));
    const view = views.get(task.id);
    showPage(view.page, view.toolbar);
    document.querySelector("#overview").setAttribute("aria-pressed","false");document.querySelector("#archives").setAttribute("aria-pressed","false");
    document.title = `${task.name} · Auto Monitor`;
    updateTask(view.task);
    view.workspace.refresh();
    void refreshLogs(view).catch(report);
    for (const view of modules.values()) {
      if (view.follow.checked) {
        for (const stream of Object.values(view.streams)) stream.node.scrollTop = stream.node.scrollHeight;
      }
    }
  });
  taskButtons.push(button);
  taskList.append(button);
  document.querySelector("#task-count").textContent = `${taskButtons.length} 个任务`;
  updateTask(task);
}

async function refreshLogs(taskView) {
  if (!visible(taskView)) return;
  await Promise.all(taskView.task.modules.map(module => {
    const view = taskView.modules.get(module.id);
    if (!view) return;
    if (!view.diskLogs) {
      const hasOutput = Object.values(view.streams).some(stream => stream.text);
      if (hasOutput && !view.panel.hasAttribute('data-has-output')) view.panel.dataset.hasOutput = "true";
      else if (!hasOutput) delete view.panel.dataset.hasOutput;
      for (const name of ["stdout", "stderr"]) renderLog(taskView, module.id, view, name, view.streams[name].text || "");
      return;
    }
    const key = JSON.stringify([module.attempt ?? 0, module.status, view.logRevision]);
    if (view.logRequest) return view.logRequest.then(() => {
      // A finish event can arrive while a selection's earlier disk read is in
      // flight. Do not mistake that running snapshot for the final log tail.
      if (visible(taskView) && !activeStates.has(module.status) && view.logKey !== key) return refreshLogs(taskView);
    });
    // Only a running module needs fallback disk snapshots. Finished logs are
    // read once per attempt/state/event; selecting a cached task reuses them.
    if (view.logKey === key && !activeStates.has(module.status)) return;
    view.logRequest = restoreLogs(taskView, module.id, view, key).finally(() => { view.logRequest = null; });
    return view.logRequest;
  }));
}

function renderLog(taskView, moduleId, view, name, text) {
  const node = view.streams[name].node;
  if (node.textContent === text) return;
  const scrollTop = node.scrollTop;
  node.textContent = text;
  taskView.dashboard.output(text, `${moduleId}:${name}`);
  node.scrollTop = view.follow.checked ? node.scrollHeight : scrollTop;
}

async function restoreLogs(taskView, moduleId, view, key) {
  const logs = await transport.moduleLogs(taskView.task.id, moduleId);
  if (!visible(taskView) || views.get(taskView.task.id) !== taskView || !logs.persistent || logs.attempt < view.attempt) return;
  view.attempt = logs.attempt;
  view.logKey = key;
  if (logs.stdout.length || logs.stderr.length) view.panel.dataset.hasOutput = "true";
  else delete view.panel.dataset.hasOutput;
  for (const name of ["stdout", "stderr"]) {
    // Disk is the authoritative snapshot; replacing avoids duplicate SSE chunks.
    const text = new TextDecoder().decode(Uint8Array.from(logs[name]));
    renderLog(taskView, moduleId, view, name, text);
    if (text) view.panel.dataset.hasOutput = "true";
  }
  if (logs.truncated) view.panel.title = "显示最近 256 KiB，可在历史日志中查看保留内容";
}

function updateTask(task) {
  const view = views.get(task.id);
  if (!view) return;
  view.task = task;
  if (view.chatLayout) view.chat.update(task);
  view.chatButton.hidden = true;
  view.supervision.update(task);
  view.management?.update(task,taskDirectoryDialog.dataset.taskId===task.id&&taskDirectoryDialog.matches(':popover-open'));
  const active = ["Running", "Pausing", "Stopping"].includes(task.status);
  const autoWaiting=automaticRecoveryPending(task),runnable=task.modules.some(module=>module.runnable),approval=task.workflow?.plan_approval?.status,needsApproval=["plan_pending","module_pending"].includes(approval);
  view.controls.get("start").hidden = active || needsApproval || !runnable || task.status === "Succeeded" || ["Paused", "Stopped", "Interrupted"].includes(task.status);
  view.controls.get("resume").hidden = active || needsApproval || !runnable || !["Paused", "Stopped", "Interrupted"].includes(task.status);
  view.controls.get("pause").hidden = !(active||autoWaiting) || ["Pausing", "Stopping"].includes(task.status);
  view.controls.get("stop").hidden = !(active||autoWaiting) || task.status === "Stopping";
  view.controls.get("pause").textContent=autoWaiting?"暂停自动恢复":"在模块结束后暂停";
  view.controls.get("stop").textContent=autoWaiting?"停止自动恢复":"停止当前命令";
  syncTaskMenu(task.id);
  view.phase?.update(task);
  const taskButton = taskButtons.find(button => button.dataset.taskId === task.id);
  if (taskButton && taskButton.dataset.taskState !== task.status) {
    taskButton.dataset.taskState = task.status;
    taskButton.querySelector('.task-state-text').textContent = statuses[task.status] ?? task.status;
    const indicator = taskButton.querySelector('.status-indicator');
    indicator.dataset.state = task.status;
    indicator.setAttribute('aria-label', statuses[task.status] ?? task.status);
    indicator.title = statuses[task.status] ?? task.status;
    filterTasks();
  }
  if (!visible(view)) return;
  const recoveryKey = ['Failed', 'Interrupted', 'Stopped'].includes(task.status)
    ? JSON.stringify([task.status, task.workflow?.calls, task.workflow?.error, task.modules.map(module => [module.attempt, module.detail])]) : '';
  if (recoveryKey && recoveryKey !== view.recoveryKey) {
    view.supervision.dataset.hasFailure = 'true';
  }
  view.recoveryKey = recoveryKey;
  const snapshot = JSON.stringify(task);
  if (view.snapshot === snapshot) {
    if (activeStates.has(task.status)) { view.agent?.tick(task); view.dashboard.tick(task); }
    return;
  }
  view.agent?.update(task);view.dashboard?.update(task);
  view.confirmation.hidden=active||!needsApproval;
  view.replan.hidden=active||!task.workflow?.recovery_replan_revision;
  view.confirmation.textContent=approval==="module_pending"?"查看待签收模块":"查看待确认方案";
  setStatus(view.taskStatus, task.status);
  for (const module of task.modules) {
    const panel = view.modules.get(module.id);
    if (!panel) continue;
    setStatus(panel.status, module.status, module.detail);
    panel.run.disabled = active;
    panel.attempt = Math.max(panel.attempt, module.attempt ?? 0);
  }
  view.snapshot = snapshot;
}

const refreshTasks = createRefreshQueue(async () => {
  const tasks = await transport.listTasks();
  if (!foreground()) return;
  updateRunningTasks(tasks);
  const incoming = new Set(tasks.map(task => task.id));
  const previousCount = taskButtons.length;
  let removedCurrent = false;
  for (let index=taskButtons.length-1; index>=0; index--) {
    const button=taskButtons[index];
    const {taskId} = button.dataset;
    if (incoming.has(taskId)) continue;
    const view = views.get(taskId);
    removedCurrent ||= detail.contains(view.page);
    if (taskDirectoryDialog.dataset.taskId === taskId) closeTaskMenu();
    view.chatLayout?.setVisible(false);view.workspace.dispose();
    for (const browser of view.page.querySelectorAll('.browser-panel')) browser.dispose?.();
    views.delete(taskId);
    button.remove();
    taskButtons.splice(index, 1);
  }
  if (taskButtons.length !== previousCount) filterTasks();
  for (const task of tasks) {
    if (!views.has(task.id)) addTask(task, transport);
    else updateTask(task);
  }
  const count = document.querySelector("#task-count"), label = `${tasks.length} 个任务`;
  if (count.textContent !== label) count.textContent = label;
  if (removedCurrent) {
    const next = taskButtons.find(button => !button.hidden) ?? taskButtons[0];
    if (next) next.click();
    else {
      showPage(welcomeState());
      document.title = "Auto Monitor";
    }
  }
  const view = [...views.values()].find(visible);
  if (view) await refreshLogs(view);
  taskPoller?.schedule();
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
  initializeSettings(transport);
  initializeArchives(transport,refreshTasks,(id)=>taskButtons.find(button=>button.dataset.taskId===id)?.click(),showPage);
  initializeOverview(transport,(id)=>taskButtons.find((button)=>button.dataset.taskId===id)?.click(),report,showPage);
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
  else showPage(welcomeState());
  initializeCreation();
  document.addEventListener("keydown", (event) => {
    if(event.defaultPrevented||event.isComposing||event.keyCode===229)return;
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter" && !document.querySelector("dialog[open]")) {
      const view=[...views.values()].find(view=>detail.contains(view.page));const run=view?.controls.get('start')?.hidden===false?view.controls.get('start'):view?.controls.get('resume')?.hidden===false?view.controls.get('resume'):null;
      if(run&&!run.disabled){event.preventDefault();run.click();}
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (!document.querySelector("#create-dialog").open) document.querySelector("#create-task").click();
    }
  });
  taskPoller = createTaskPoller({ refresh: refreshTasks, onError: report, focus: transport.nativeWindow ? window : null, delay: () =>
    [...views.values()].some(({task,supervision}) => activeStates.has(task.status) || automaticRecoveryPending(task) || supervision.isAnalyzing() || task.workflow?.input_reviews?.some(row => row.status === 'analyzing')) ? 2000 : 10000 });
  taskPoller.schedule();
  window.addEventListener("pagehide", () => taskPoller.stop(), { once: true });
  if(transport.desktopReady){
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    await transport.desktopReady();
  }
}

initialize().catch((error) => {
  toolbarSlot.replaceChildren();
  detail.textContent = "";
  report(error);
});
