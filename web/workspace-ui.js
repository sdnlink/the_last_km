// AM-CONTRACT SCROLL_REGISTER: SCROLL1/PRESERVE1：executionDashboard.register沿既有name/pane/target注册跟随器，延迟解析history挂载；共享模式仅selected===name返回feed，其余null，非共享返回原target；保留raw checkbox与可访问名称，视图切换仅刷新当前实例。
// AM-CONTRACT CHAT_DASHBOARD: 输入沿冻结签名，职责：执行过程与结论沿既有菜单选择，保留统一对话区显示；移除修正报告入口并阻止后台输出切换视图。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_MENU_ALIGN: 输入沿冻结签名，职责：所有workspace菜单以右边缘对齐，限定视口且保留键盘导航。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT NAV1: 将资源配额原面板移入运行与资源，将缓存清理原表单移入日志保留与清理；移除重复菜单并迁移旧本地导航值。 验收：UI3
// AM-CONTRACT MENU2: workspaceTabs保留任务管理对话框在任务页，设置导航不再列出任务管理；右键入口仍能打开报告修正。验收NAV1
// AM-CONTRACT SHARED_NAV: 菜单choose时合并composer调用syncInput决定当前用途显隐，未合并沿原逻辑；交付收起切换沿原按钮但显式聚焦当前可见textarea，禁止把隐藏需求重新显示。 输入为所属任务现有DOM，输出为单一可见输入；用途切换不提交或清理，错误保留原表单与草稿。
// AM-CONTRACT STATS_ROUTE: workspaceTabs移除统计标签，将统计与usage原节点交给settings；旧statistics选择迁移settings/runtime并选择实际runtime面板，保存失败沿原catch。输入为既有页面和task，输出唯一导航，原监听/实时更新保持。验收MERGE1、KEEP1。
// AM-CONTRACT RUNTIME_MERGE: taskSettings将statistics、usage、quotas原节点合并runtime，命令任务补同名容器；runtime标记响应式网格，旧usage偏好归并runtime，保留表单节点和版本/错误处理。输入为已有settings节点，输出菜单及布局，局部迁移不触发保存。验收MERGE1、DENSE1、KEEP1。
import {followLatest} from './log-ui.js';
// Reuse the existing panels and listeners; navigation only changes their placement.
let sequence=0;
const svgNS='http://www.w3.org/2000/svg';
export function settingsIcon(){
 const svg=document.createElementNS(svgNS,'svg');svg.setAttribute('viewBox','0 0 24 24');svg.setAttribute('aria-hidden','true');
 const path=document.createElementNS(svgNS,'path');path.setAttribute('d','m9 3-.6 2.4-2 .9L4.2 6 2.8 8.5l1.6 1.8v2.4L2.8 14.5 4.2 17l2.2-.3 2 .9L9 20h3l.6-2.4 2-.9 2.2.3 1.4-2.5-1.6-1.8v-2.4l1.6-1.8L16.8 6l-2.2.3-2-.9L12 3Z');
 const circle=document.createElementNS(svgNS,'circle');circle.setAttribute('cx','10.5');circle.setAttribute('cy','11.5');circle.setAttribute('r','3');svg.append(path,circle);return svg;
}
export function workspaceTabs(page,task){
 const id=`workspace-${++sequence}`,tabs=document.createElement('nav'),body=document.createElement('div');tabs.className='workspace-tabs';tabs.setAttribute('role','tablist');tabs.setAttribute('aria-label','任务工作区');body.className='workspace-content';
 const header=page.querySelector('.task-toolbar'),browserTools=page.querySelector('.browser-toolbar');
 const panes=new Map(),buttons=new Map();let settingsView=null,executionMenu=null,composerToggle=null,assignments=null;
 const choose=name=>{
  if(name==='statistics'){name='settings';try{localStorage.setItem(`auto-monitor.settings.${task.id}`,'runtime');}catch{}settingsView?.select(settings.querySelector('[data-settings-section=runtime]'));}
  if(!panes.has(name))name='activity';
  if(name!=='activity')executionMenu?.close();
  if(name!=='settings')settingsView?.close();
  for(const [key,pane]of panes){pane.hidden=key!==name;const button=buttons.get(key);button.setAttribute('aria-selected',String(key===name));button.tabIndex=key===name?0:-1;}
  if(browserTools)browserTools.hidden=name!=='browser';
  assignments?.setActive(name==='assignments');
  if(name==='delivery'){const history=panes.get(name).querySelector('.history-panel');if(history)history.open=true;}
  if(composer&&composerToggle){
   const input=composer.querySelector('form'),draft=input.elements.namedItem('text').value.trim()||composer.querySelector('.composer-attachments')?.childElementCount;
   const compact=['delivery','assignments'].includes(name);
   const expanded=!compact||composer.dataset.deliveryExpanded==='true'||(composer.dataset.deliveryExpanded!=='false'&&Boolean(draft));
   if(composer.syncInput)composer.syncInput(expanded);else input.hidden=!expanded;composerToggle.hidden=!compact;composerToggle.textContent=expanded?'收起输入':'展开输入';composerToggle.setAttribute('aria-expanded',String(expanded));
  }
  page.dataset.workspaceView=name;page.querySelector('.execution-dashboard')?.refreshLogViews?.();if(name==='settings')settingsView?.restore();if(name==='requirements')void panes.get(name).querySelector('.requirement-overview')?.load();
  try{localStorage.setItem(`auto-monitor.workspace.${task.id}`,name);}catch{}
 };
 for(const [name,label]of [['activity','执行'],['requirements','需求'],['assignments','派单'],['delivery','交付'],['browser','浏览器'],['settings','任务配置']]){
  if(name==='browser'&&task.kind==='legacy')continue;
  if(['requirements','assignments'].includes(name)&&task.kind!=='agent')continue;
  const button=document.createElement('button'),pane=document.createElement('section');button.type='button';button.textContent=label;
  if(name==='settings'){button.prepend(settingsIcon());button.className='settings-tab';}
  button.id=`${id}-${name}-tab`;button.setAttribute('role','tab');button.setAttribute('aria-controls',`${id}-${name}`);pane.id=`${id}-${name}`;pane.setAttribute('role','tabpanel');pane.setAttribute('aria-labelledby',button.id);pane.dataset.workspacePane=name;panes.set(name,pane);buttons.set(name,button);
  button.addEventListener('click',()=>choose(name));button.addEventListener('keydown',event=>{
   const menu=name==='activity'?executionMenu:name==='settings'?settingsView:null;
   if(menu&&event.key==='ArrowDown'&&!event.isComposing){
    event.preventDefault();choose(name);menu.open();return;
   }
   if(event.isComposing||!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;
   event.preventDefault();const names=[...panes.keys()],index=names.indexOf(name),next=event.key==='Home'?0:event.key==='End'?names.length-1:(index+(event.key==='ArrowRight'?1:-1)+names.length)%names.length;
   choose(names[next]);buttons.get(names[next]).focus();
  });tabs.append(button);body.append(pane);
 }
 page.addEventListener('show-task-activity',()=>choose('activity'));
 page.addEventListener('show-task-requirements',()=>{choose('requirements');panes.get('requirements').querySelector('.requirement-workspace').showOverview();});
 const activity=panes.get('activity'),settings=panes.get('settings');
 const raw=document.createElement('details'),rawTitle=document.createElement('summary'),rawBody=document.createElement('div');raw.className='execution-raw';rawTitle.textContent='原始日志与审查';rawBody.className='execution-raw-body';raw.append(rawTitle,rawBody);
 let dashboard=null,composer=null;
 for(const node of [...page.children]){
  if(node.classList.contains('task-toolbar'))continue;
  if(node.classList.contains('agent-progress')&&task.kind==='legacy'){activity.append(node);continue;}
  if(node.classList.contains('agent-progress')){
   for(const part of [...node.children]){
    if(part.classList.contains('assignment-records')){
     assignments=part;panes.get('assignments').append(part);
    }else if(part.tagName==='DETAILS'){
     const name=part.querySelector(':scope>summary')?.textContent;
     if(part.dataset.settingsSection==='requirements')panes.get('requirements').append(part);
     else if(part.dataset.settingsSection==='usage'){part.open=true;settings.append(part);}
     else if(part.dataset.settingsSection)settings.append(part);
     else panes.get(['业务交付','交付版本','需求与验收','模块与逐条需求验收','设计图纸','项目版本记录'].includes(name)?'delivery':name==='项目预览'?'browser':'settings').append(part);
    }else if(part.tagName==='P'&&part.getAttribute('role')==='status'){part.classList.add('execution-summary');rawBody.prepend(part);}
    else if(part.classList.contains('browser-panel'))panes.get('browser').append(part);
    else if(part.classList.contains('requirement-workspace'))panes.get('requirements').append(part);
    else if(part.classList.contains('workspace-composer'))composer=part;
    else rawBody.append(part);
   }
   node.remove();
  }else if(node.classList.contains('execution-statistics')){if(task.kind!=='legacy')settings.prepend(node);else node.remove();}
  else if(node.classList.contains('execution-dashboard')){dashboard=node;activity.append(node);}
  else if(node.classList.contains('panel')||node.classList.contains('empty-state'))rawBody.append(node);
  else if(node.classList.contains('browser-panel'))panes.get('browser').append(node);
  else if(node.classList.contains('task-management'))continue;
  else settings.append(node);
 }
 if(dashboard&&task.kind!=='legacy'){
  dashboard.attachRaw(raw);
  executionMenu=dashboard.attachMenu(buttons.get('activity'),header);
  dashboard.querySelector('.execution-open-browser').addEventListener('click',()=>{choose('browser');buttons.get('browser').focus();});
 }else activity.append(raw);
 settingsView=taskSettings(settings,task,id,buttons.get('settings'),header);
 header.append(tabs);if(browserTools){header.insertBefore(browserTools,tabs);browserTools.setAttribute('aria-controls',panes.get('browser').id);}
 page.append(body);if(composer){
  page.classList.add('has-composer');page.append(composer);
  composerToggle=document.createElement('button');composerToggle.type='button';composerToggle.hidden=true;
  composerToggle.addEventListener('click',()=>{composer.dataset.deliveryExpanded=String(composerToggle.getAttribute('aria-expanded')!=='true');choose(page.dataset.workspaceView);if(composerToggle.getAttribute('aria-expanded')==='true')composer.querySelector('form:not([hidden]) textarea').focus();});
  composer.querySelector(':scope>header').append(composerToggle);
 }let initial='activity';try{initial=localStorage.getItem(`auto-monitor.workspace.${task.id}`)||initial;}catch{}choose(initial);
 return {choose,refresh(){dashboard?.refreshLogViews?.();assignments?.setActive(page.dataset.workspaceView==='assignments');},dispose(){assignments?.setActive(false);dashboard?.disposeLogViews?.();},openSettings(panel){choose('settings');settingsView.select(panel);}};
}

function taskSettings(root,task,id,trigger,header){
 let runtime=root.querySelector(':scope>details[data-settings-section="runtime"]'),quotas=[...root.querySelectorAll(':scope>details')].find(panel=>panel.querySelector(':scope>summary')?.textContent==='资源配额'),retention=root.querySelector(':scope>.retention-panel'),cache=runtime?.querySelector('form[data-operation="cache-cleanup"]');
 const statistics=root.querySelector(':scope>.execution-statistics'),usage=root.querySelector(':scope>[data-settings-section="usage"]');
 if(!runtime&&statistics){runtime=element('details');runtime.dataset.settingsSection='runtime';runtime.append(element('summary',null,'运行与资源'));root.prepend(runtime);}
 if(runtime){runtime.classList.add('runtime-layout');runtime.querySelector(':scope>summary').after(...[statistics,usage].filter(Boolean));}
 if(runtime&&quotas)runtime.append(quotas);
 if(retention&&cache)retention.append(cache);
 const panels=[...root.querySelectorAll(':scope>details:has(>summary)')];
 const priority=panel=>panel.dataset.settingsSection==='roles'?0:panel.dataset.settingsSection==='runtime'?1:2;
 panels.sort((a,b)=>priority(a)-priority(b));
 const content=element('div','task-settings-content');
 const menu=workspaceMenu(id+'-settings','任务设置分类');
 const options=new Map();
 let selected=null;
 const select=panel=>{
  if(!options.has(panel))return;
  selected=panel;
  for(const [entry,option] of options){
   entry.hidden=entry!==panel;
   option.setAttribute('aria-checked',String(entry===panel));
  }
  panel.open=true;
  if(panel===runtime&&quotas)quotas.open=true;
  try{localStorage.setItem(`auto-monitor.settings.${task.id}`,options.get(panel).dataset.category);}catch{}
 };
 for(const [index,panel] of panels.entries()){
  const title=panel.querySelector(':scope>summary').textContent;
  panel.id=`${id}-setting-${index}`;
  const option=menuOption(panel.id,title);
  option.dataset.category=panel.dataset.settingsSection||title;
  const heading=element('h2',null,title);
  heading.id=panel.id+'-heading';
  const pageHeader=element('header','task-settings-header');
  pageHeader.append(heading);
  const action=panel.querySelector(':scope>button');
  if(action)pageHeader.append(action);
  panel.querySelector(':scope>summary').after(pageHeader);
  panel.setAttribute('role','region');
  panel.setAttribute('aria-labelledby',heading.id);
  options.set(panel,option);
  menu.append(option);
  content.append(panel);
 }
 content.append(...root.children);
 root.append(content);
 const popup=attachWorkspaceMenu(trigger,header,menu,options,()=>selected,select);
 return {...popup,select,restore(){
  if(selected)return;
  let saved='';try{saved=localStorage.getItem(`auto-monitor.settings.${task.id}`)||'';}catch{}
  if(['资源配额','资源与配额','usage'].includes(saved))saved='runtime';
  if(['任务巡检','recovery-followup','持续跟踪与恢复'].includes(saved))saved='monitor';
  select(panels.find(panel=>options.get(panel).dataset.category===saved)||panels[0]);
 }};
}

function workspaceMenu(id,label){
 const menu=element('div','workspace-menu');
 menu.id=id+'-menu';
 menu.setAttribute('role','menu');
 menu.setAttribute('aria-label',label);
 menu.setAttribute('popover','auto');
 return menu;
}

function menuOption(panelId,title){
 const option=element('button',null,title);
 option.type='button';
 option.tabIndex=-1;
 option.id=panelId+'-option';
 option.setAttribute('role','menuitemradio');
 option.setAttribute('aria-controls',panelId);
 option.setAttribute('aria-checked','false');
 return option;
}

function attachWorkspaceMenu(trigger,header,menu,options,selected,select){
 trigger.classList.add('workspace-menu-trigger');
 trigger.setAttribute('aria-haspopup','menu');
 trigger.setAttribute('popovertarget',menu.id);
 trigger.setAttribute('aria-controls',`${trigger.getAttribute('aria-controls')} ${menu.id}`);
 trigger.setAttribute('aria-expanded','false');
 header.append(menu);
 const isOpen=()=>menu.matches(':popover-open');
 const close=()=>{if(isOpen())menu.hidePopover();};
 const open=()=>{if(!isOpen())menu.showPopover();else options.get(selected())?.focus();};
 menu.addEventListener('beforetoggle',event=>{
  if(event.newState!=='open')return;
  const bounds=trigger.getBoundingClientRect();
  menu.style.left=`${Math.max(8,Math.min(bounds.right-200,innerWidth-208))}px`;
  menu.style.top=`${bounds.bottom}px`;
  menu.style.maxHeight=`${Math.max(96,innerHeight-bounds.bottom-12)}px`;
 });
 menu.addEventListener('toggle',()=>{
  const expanded=isOpen();
  trigger.setAttribute('aria-expanded',String(expanded));
  if(expanded)options.get(selected())?.focus();
 });
 for(const [name,option] of options){
  option.addEventListener('click',()=>{select(name);close();trigger.focus();});
 }
 menu.addEventListener('keydown',event=>{
  if(event.isComposing)return;
  if(event.key==='Tab'){close();trigger.focus();return;}
  if(event.key==='Escape'){event.preventDefault();close();trigger.focus();return;}
  if(!['ArrowDown','ArrowUp','Home','End'].includes(event.key))return;
  event.preventDefault();
  const items=[...options.values()],index=items.indexOf(event.target);
  const next=event.key==='Home'?0:event.key==='End'?items.length-1:
   (index+(event.key==='ArrowDown'?1:-1)+items.length)%items.length;
  items[next].focus();
 });
 return {open,close};
}

const phaseNames={plan:'需求规划',spec_check:'需求基线检查',plan_assignments:'Worker 拆解',coverage:'需求覆盖复核',execute:'实施与验证',verify:'客观检查',review:'独立审查',rebuttal:'问题回应',arbitrate:'争议裁决',arbitration_check:'争议检查复验',integrate:'合入回归',recover:'异常仲裁',waiting:'等待恢复条件',done:'交付完成'};
export function workflowStepId(workflow,phase=workflow?.phase){
 if(['plan','spec_check','plan_assignments','coverage'].includes(phase))return workflow?.design_requirement;
 return workflow?.assignment?.id;
}
// A task's phase belongs to its sidebar card, including tasks not selected.
export function taskPhase(task){
 const node=document.createElement('span');node.className='task-phase';
 let key='';
 const update=next=>{
  const active=['Running','Pausing','Stopping'].includes(next.status),w=next.workflow;
  const analyzing=w?.input_reviews?.some(row=>row.status==='analyzing');
  const phase=analyzing?'input-analysis':w?.phase||'command';
  const role=analyzing?'Reviewer':({plan:'Reviewer',coverage:'Reviewer',execute:'Worker',review:'Reviewer',recover:'Referee'})[phase]||'';
  const label=analyzing?'需求分析':w?(phaseNames[phase]||phase||'准备任务'):active?'正在执行命令':next.status==='Succeeded'?'命令执行完成':'等待执行';
  const nextKey=JSON.stringify([phase,role,label,active||analyzing]);if(key===nextKey)return;key=nextKey;
  node.dataset.phase=phase;node.dataset.active=String(active||analyzing);node.setAttribute('aria-label',`当前阶段：${role?role+' · ':''}${label}`);
  const actor=document.createElement('span'),name=document.createElement('span');actor.className='task-phase-role';actor.textContent=role;actor.hidden=!role;name.className='task-phase-name';name.textContent=label;node.replaceChildren(actor,name);
 };
 update(task);return {node,update};
}
function element(tag,className,text){const node=document.createElement(tag);if(className)node.className=className;if(text)node.textContent=text;return node;}
const roleIcons={Worker:'⚒',Reviewer:'✓',Referee:'⚖',Watcher:'◉','命令':'›','角色未记录':'?'};
function conclusionRole(report){
 if(Object.hasOwn(roleIcons,report.role))return report.role;
 if(report.action==='submit')return 'Worker';
 if(['accept','revise','dispatch'].includes(report.action))return 'Reviewer';
 if(['retry_worker','retry_reviewer'].includes(report.action))return 'Referee';
 return '角色未记录';
}
function roleLabel(role){
 const badge=element('span','execution-role');
 badge.dataset.role=role;
 const icon=element('span','execution-role-icon',roleIcons[role]);
 icon.setAttribute('aria-hidden','true');
 badge.append(icon,element('span',null,role));
 return badge;
}
function conclusionDetails(value){
 const body=element('div','conclusion-detail');
 const add=(title,text)=>{if(!text)return;body.append(element('h4',null,title),element('p',null,text));};
 if(typeof value==='string'){add('具体情况',value);return body;}
 add('结论',value.summary);
 add('等待条件',value.wait_condition);
 for(const [key,title]of [['blockers','未解决的问题'],['requests','下一步要求']]){
  const rows=(value[key]||[]).filter(row=>typeof row==='string');if(!rows.length)continue;
  const list=element('ul');for(const row of rows)list.append(element('li',null,row));body.append(element('h4',null,title),list);
 }
 const next={dispatch:'Worker 将按 Reviewer 的派单实施。',submit:'候选成果已提交，等待 Reviewer 审查。',revise:'需要按审核意见返工，再提交 Reviewer 复核。',replan:'需求将交给 Reviewer 重新拆解。',retry_worker:'将由 Worker 沿当前派单继续处理。',retry_reviewer:'将由 Reviewer 复核保留的候选成果。'}[value.action];add('后续处理',next);
 if(value.kind==='accepted'){
  add('验收结果',value.available?'Reviewer 已接收这项交付，所需检查已通过。':'Reviewer 已接收这项交付，仍有检查需要补充。');
  add('代码状态',value.written_to_directory?'已将验收通过的改动写回项目目录。':value.merged?'代码已合入原分支。':value.commit?'代码已生成 Git 提交。':'尚未记录 Git 提交。');
 }
 const technical=element('details','conclusion-technical'),raw=element('pre');technical.append(element('summary',null,'技术详情'));raw.textContent=JSON.stringify(value,null,2);technical.append(raw);body.append(technical);return body;
}
// AM-CONTRACT FEED_FOLLOW: 统一消息区域的跟随目标。输入任务，输出执行看板，跟随最新作用于实际滚动容器。验收FEED1
export function executionDashboard(task){
 const panel=element('section','execution-dashboard');panel.setAttribute('aria-label','任务执行看板');
 const feed=element('section','execution-feed'),feedHeader=element('header','execution-feed-heading'),signal=element('span','execution-signal');
 const conclusions=element('ol','execution-conclusions');conclusions.setAttribute('aria-label','执行结论');
 const events=element('ol','execution-events');events.setAttribute('aria-label','任务动态');
 const process=element('details','execution-process'),processTitle=element('summary',null,'执行过程');process.append(processTitle,events);
 const empty=element('p','execution-empty','暂无执行结论');
 const conclusionPane=element('section','execution-conclusion-pane');conclusionPane.append(empty,conclusions);
 const panes=new Map([['conclusions',conclusionPane],['process',process]]),buttons=new Map(),followers=new Map();let selected='conclusions';
 const unique=`execution-${++sequence}`,menu=workspaceMenu(unique,'执行记录');
 function chooseLog(name){
  if(!panes.has(name))return;
  selected=name;
  for(const [key,pane] of panes){
   const active=key===name;
   pane.hidden=key==='raw' ? !active : name==='raw' && key==='process';
   if(pane.tagName==='DETAILS')pane.open=key==='raw'?active:true;
   buttons.get(key).setAttribute('aria-checked',String(active));
   followers.get(key).button.hidden=!active;
  }
  followers.get(name).refresh();
 }
 for(const [name,title] of [['conclusions','执行结论'],['process','执行过程'],['raw','原始日志与审查']]){
  const item=menuOption(`${unique}-${name}`,title);
  menu.append(item);
  buttons.set(name,item);
 }
 panel.attachMenu=(trigger,header)=>attachWorkspaceMenu(trigger,header,menu,buttons,()=>selected,chooseLog);
 const actions=element('div','execution-log-actions');
 const blocker=element('section','execution-blocker');
 blocker.setAttribute('aria-label','阻塞原因');
 blocker.hidden=true;
 const failedStep=element('strong');
 const failureReason=element('p');
 const recoveryStep=element('p');
 const correctionLink=element('button',null,'查看错误与修正');correctionLink.type='button';
 correctionLink.addEventListener('click',()=>panel.dispatchEvent(new Event('open-report-correction')));
 const logsLink=element('button',null,'查看原始日志');
 logsLink.type='button';
 logsLink.addEventListener('click',()=>{chooseLog('raw');panes.get('raw')?.focus();});
 const browserLink=element('button','execution-open-browser','打开项目预览');
 browserLink.type='button';
 blocker.append(failedStep,failureReason,recoveryStep,correctionLink,logsLink,browserLink);
 function register(name,pane,target){pane.id=`${unique}-${name}`;pane.dataset.executionView=name;pane.tabIndex=0;pane.setAttribute('role','region');pane.setAttribute('aria-labelledby',buttons.get(name).id);const follower=followLatest(target,buttons.get(name).textContent,{nested:name==='raw',scrollTarget:()=>feed.querySelector('.task-chat-history-area')?(selected===name?feed:null):target,onChange:value=>{if(name==='raw')for(const input of pane.querySelectorAll('.log-follow input'))input.checked=value;}});followers.set(name,follower);actions.append(follower.button);}
 register('conclusions',conclusionPane,conclusionPane);register('process',process,events);
 feedHeader.replaceChildren(actions,signal);feed.append(feedHeader,blocker,conclusionPane,process);
 panel.attachRaw=raw=>{panes.set('raw',raw);register('raw',raw,raw.querySelector('.execution-raw-body'));feed.append(raw);chooseLog(selected);};
 panel.refreshLogViews=()=>followers.get(selected)?.refresh();panel.disposeLogViews=()=>{for(const follower of followers.values())follower.dispose();};
 chooseLog(selected);
 const statistics=element('section','execution-statistics');statistics.setAttribute('aria-label','任务统计');
 const current=element('div','execution-current'),stage=element('h3'),objective=element('p');objective.dataset.userContent='';current.append(stage,objective);
 const meter=element('progress');meter.setAttribute('aria-label','任务交付进度');meter.max=1;meter.value=0;
 const facts=element('dl','execution-facts'),values={};
 for(const [key,title]of [['assignment','当前条目'],['calls','模型调用'],['elapsed','累计时长'],['accepted','已接收交付']]){const group=element('div'),dt=element('dt',null,title),dd=element('dd');values[key]=dd;group.append(dt,dd);facts.append(group);}
 statistics.append(element('h2',null,'统计'),current,meter,facts);panel.append(feed);
 let lastKey=null;
 const snapshots=new Map(),lastOutput=new Map(),acceptedDeliveries=new Set(),pendingEvents=[];
 const displayedReports=new Set(),reportedMessages=new Map();
 const eventCount=()=>Math.min(80,events.childElementCount+pendingEvents.length);
 function processCount(){const text=`执行过程（${eventCount()}）`;if(processTitle.textContent!==text)processTitle.textContent=text;}
 process.addEventListener('toggle',()=>{if(!process.open||!pendingEvents.length)return;const pending=pendingEvents.splice(0);for(const row of pending)record(...row);});
 function record(text,kind='state',timeValue=Date.now(),detail='',role='Watcher'){
  if(kind!=='conclusion'&&!process.open){pendingEvents.push([text,kind,timeValue,detail]);if(pendingEvents.length>80)pendingEvents.shift();processCount();return;}
  const target=kind==='conclusion'?conclusions:events;
  const item=element('li',`execution-event execution-event-${kind}`),time=element('time'),disclosure=element('details'),summary=element('summary');
  const date=new Date(timeValue);
  time.dateTime=date.toISOString();
  time.textContent=date.toLocaleString(document.documentElement.lang,{
   year:'numeric',month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',second:'2-digit',hourCycle:'h23',
  });
  summary.textContent=text.replace(/\s+/g,' ').slice(0,160);summary.dataset.userContent='';
  const message=conclusionDetails(detail||text);message.dataset.userContent='';disclosure.append(summary,message);
  const metadata=kind==='conclusion'?element('div','execution-event-meta'):time;
  if(kind==='conclusion')metadata.append(roleLabel(role),time);
  item.append(metadata,disclosure);target.append(item);while(target.children.length>80)target.firstElementChild.remove();empty.hidden=!!conclusions.childElementCount;
  processCount();
  followers.get(kind==='conclusion'?'conclusions':'process').refresh();
 }
 function update(next){
  const w=next.workflow,active=['Running','Pausing','Stopping'].includes(next.status),phase=w?.phase;
  const stepId=workflowStepId(w);
  const intervention=w?.intervention;
  const interventionLabel={
   plan_confirmation:'等待方案确认',module_signoff:'等待模块签收',budget:'等待补充预算',
   external_wait:'等待恢复条件',manual_recovery:'等待人工处理',arbitration:'等待异常仲裁',
   execution_failure:'执行受阻'
  }[intervention?.kind];
  panel.dataset.active=String(active);signal.textContent=active?'运行中':next.status==='Succeeded'?'已完成':next.status==='Pending'?'待运行':next.status==='Failed'?(interventionLabel||'执行受阻'):next.status==='Paused'?'已暂停':next.status==='Stopped'?'已停止':'未运行';
  const failedModule=next.modules.find(module=>['Failed','Interrupted'].includes(module.status));
  const cause=w?.error||failedModule?.detail||'';
  const failure=w?.execution_blocker;
  const blocked=['Failed','Interrupted'].includes(next.status)
   || (next.status==='Stopped'&&Boolean(failure));
  blocker.hidden=!blocked;
  if(blocked){
   const failedPhase=failure?.phase||w?.recovery_wait?.resume_phase||phase;
   const step=phaseNames[failedPhase]||failedModule?.name||'执行受阻';
   const assignment=failure?.task_id||workflowStepId(w,failedPhase);
   const failureText=failure?.reason||intervention?.reason||cause||'请查看原始日志中的错误输出';
   const nextStep=failure?.wait_condition||w?.recovery_wait?.condition;
   const content=[
    [failedStep,assignment?`${step} · ${assignment}`:step],
    [failureReason,failureText],
    [recoveryStep,nextStep&&nextStep!==failureText?nextStep:'']
   ];
   for(const [node,text] of content)if(node.textContent!==text)node.textContent=text;
   recoveryStep.hidden=!recoveryStep.textContent;
   correctionLink.hidden=true;
   browserLink.hidden=!/浏览器|browser|WebView/i.test(failureText+' '+(nextStep||''));
  }
  const accepted=(w?.deliveries||[]).filter(row=>row.kind==='accepted').length;
  const completed=next.modules.filter(m=>m.status==='Succeeded').length;
  stage.textContent=w?(phaseNames[phase]||phase||'准备任务'):active?'正在执行命令':next.status==='Succeeded'?'命令执行完成':'等待执行';
  objective.textContent=w?(w.error||w.recovery_wait?.condition||(w.assignment?.id===stepId?w.assignment?.objective:'')||''):(next.modules.find(m=>m.status==='Running')?.name||next.modules[0]?.detail||'');
  values.assignment.textContent=stepId||'—';values.calls.textContent=w?`${w.total_usage?.calls??w.calls} / ${w.max_agent_calls}`:'—';tick(next);values.accepted.textContent=w?String(accepted):`${completed} / ${next.modules.length}`;
  const configured=w?.acceptance?.requirements||[],total=configured.length||next.modules.length,finished=configured.length?configured.filter(row=>row.status==='accepted').length:completed;
  meter.max=Math.max(1,total);meter.value=next.status==='Succeeded'?meter.max:finished;meter.setAttribute('aria-valuetext',`${finished} / ${total} 已完成`);
  const key=JSON.stringify([next.status,phase,w?.calls,stepId,w?.error,accepted]);
  if(key!==lastKey){const initial=lastKey===null;lastKey=key;if(!initial||active||next.status!=='Pending')record(`${stage.textContent}${stepId?' · '+stepId:''}${w?.error?' · '+w.error:''}`);}
  for(const delivery of w?.deliveries||[]){
   if(delivery.kind!=='accepted')continue;
   const id=JSON.stringify([delivery.repository,delivery.task_id,delivery.commit,delivery.accepted_at]);if(acceptedDeliveries.has(id))continue;acceptedDeliveries.add(id);
   record(`Reviewer 已接收 ${delivery.task_id} 的交付${delivery.written_to_directory?'，改动已写回项目目录。':delivery.merged?'，代码已合入原分支。':delivery.commit?'，代码已提交。':'。'}`,'conclusion',delivery.accepted_at?delivery.accepted_at*1000:Date.now(),delivery,'Reviewer');
  }
  const outcome=next.status==='Succeeded'?'任务已完成':w?.error||(['Failed','Interrupted'].includes(next.status)?next.modules.find(m=>m.detail)?.detail:'');
  if(outcome&&panel.dataset.outcome!==outcome){panel.dataset.outcome=outcome;record(outcome,'conclusion');}
 }
 function tick(next){
  const w=next.workflow,active=['Running','Pausing','Stopping'].includes(next.status);
  const elapsed=(w?.total_usage?.seconds??w?.elapsed_seconds??0)+(active&&w?.active_since?Math.max(0,Date.now()/1000-w.active_since):0);
  const text=w?`${Math.floor(elapsed/60)}分 ${Math.floor(elapsed%60)}秒`:'—';
  if(values.elapsed.textContent!==text)values.elapsed.textContent=text;
 }
 function output(value,source='default'){
  const before=snapshots.get(source)||'';if(before===value)return;snapshots.set(source,value);
  const from=value.startsWith(before)?before.lastIndexOf('\n')+1:0;
  const lines=value.slice(from).split('\n');
  const agent=task.kind==='agent';
  for(const line of agent?lines:lines.slice(-80)){
   let event,text='',report;
   try{event=JSON.parse(line);}catch{if(line&&!line.startsWith('{'))text=line;}
   const item=event?.item;
   if(item?.type==='agent_message'){
    text=item.text||'';
    try{report=JSON.parse(text);}catch{}
   }else if(item?.type==='command_execution')text=item.command||'';
   else if(event?.type==='error')text=event.message||'';
   else if(typeof event?.summary==='string')report=event;
   const legacy=line.match(/^\[(\d+)\]\s+(dispatch|submit|accept|revise|replan|wait|retry_worker|retry_reviewer)[：:]\s*(.+)$/);
   const canonical=event?.type==='auto_monitor.conclusion';
   if(legacy||canonical){
    let at,key;
    if(legacy){
     const [,seconds,action,summary]=legacy;
     report={...reportedMessages.get(JSON.stringify([action,summary])),action,summary};
     at=Number(seconds);
     key=JSON.stringify([source,at,action,summary]);
    }else{
     report=event;
     at=event.at;
     key=JSON.stringify([source,event.call,event.at]);
    }
    if(!displayedReports.has(key)&&report.summary?.trim()&&Number.isFinite(at)){
     displayedReports.add(key);
     if(displayedReports.size>512)displayedReports.delete(displayedReports.values().next().value);
     record(report.summary,'conclusion',at*1000,report,conclusionRole(report));
    }
    continue;
   }
   if(typeof report?.summary==='string'&&report.summary.trim()){
    text=report.summary;
    if(agent){
    const key=JSON.stringify([report.action,report.summary]);
     reportedMessages.set(key,report);
     if(reportedMessages.size>80)reportedMessages.delete(reportedMessages.keys().next().value);
    }else if(text!==lastOutput.get(source)){
     record(text.slice(0,16384),'conclusion',Date.now(),report,'命令');
     lastOutput.set(source,text);
     continue;
    }
   }
   if(!text||text===lastOutput.get(source))continue;
   lastOutput.set(source,text);
   record(text.slice(0,16384),'output');
  }
 }

 update(task);return {panel,statistics,update,tick,output};
}
