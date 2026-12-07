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
 const panes=new Map(),buttons=new Map();let settingsView=null;
 const choose=name=>{
  if(!panes.has(name))name='activity';
  for(const [key,pane]of panes){pane.hidden=key!==name;const button=buttons.get(key);button.setAttribute('aria-selected',String(key===name));button.tabIndex=key===name?0:-1;}
  page.dataset.workspaceView=name;if(name==='settings')settingsView?.restore();
  try{localStorage.setItem(`auto-monitor.workspace.${task.id}`,name);}catch{}
 };
 for(const [name,label]of [['activity','执行'],['browser','浏览器'],['delivery','交付'],['settings','设置']]){
  if(name==='browser'&&task.kind==='legacy')continue;
  const button=document.createElement('button'),pane=document.createElement('section');button.type='button';button.textContent=label;
  if(name==='settings'){button.prepend(settingsIcon());button.className='settings-tab';}
  button.id=`${id}-${name}-tab`;button.setAttribute('role','tab');button.setAttribute('aria-controls',`${id}-${name}`);pane.id=`${id}-${name}`;pane.setAttribute('role','tabpanel');pane.setAttribute('aria-labelledby',button.id);pane.dataset.workspacePane=name;panes.set(name,pane);buttons.set(name,button);
  button.addEventListener('click',()=>choose(name));button.addEventListener('keydown',event=>{
   if(event.isComposing||!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;
   event.preventDefault();const names=[...panes.keys()],index=names.indexOf(name),next=event.key==='Home'?0:event.key==='End'?names.length-1:(index+(event.key==='ArrowRight'?1:-1)+names.length)%names.length;
   choose(names[next]);buttons.get(names[next]).focus();
  });tabs.append(button);body.append(pane);
 }
 const activity=panes.get('activity'),settings=panes.get('settings');
 const raw=document.createElement('details'),rawTitle=document.createElement('summary'),rawBody=document.createElement('div');raw.className='execution-raw';rawTitle.textContent='原始日志与审查';rawBody.className='execution-raw-body';raw.append(rawTitle,rawBody);
 let dashboard=null;
 for(const node of [...page.children]){
  if(node.classList.contains('task-toolbar'))continue;
  if(node.classList.contains('agent-progress')&&task.kind==='legacy'){activity.append(node);continue;}
  if(node.classList.contains('agent-progress')){
   for(const part of [...node.children]){
    if(part.tagName==='DETAILS'){
     const name=part.querySelector(':scope>summary')?.textContent;
     if(name==='派单与审查记录')rawBody.append(part);
     else if(part.dataset.settingsSection)settings.append(part);
     else panes.get(['业务交付','交付版本','需求与验收','模块与逐条需求验收'].includes(name)?'delivery':name==='项目预览'?'browser':'settings').append(part);
    }else if(part.tagName==='P'&&part.getAttribute('role')==='status'){part.classList.add('execution-summary');page.insertBefore(part,node);}
    else if(part.classList.contains('browser-panel'))panes.get('browser').append(part);
    else rawBody.append(part);
   }
   node.remove();
  }else if(node.classList.contains('execution-dashboard')){dashboard=node;activity.append(node);}
  else if(node.classList.contains('panel')||node.classList.contains('empty-state'))rawBody.append(node);
  else if(node.classList.contains('browser-panel'))panes.get('browser').append(node);
  else settings.append(node);
 }
 if(dashboard&&task.kind!=='legacy')dashboard.querySelector('.execution-feed').append(raw);else activity.append(raw);
 settingsView=taskSettings(settings,task,id);
 page.append(tabs,body);let initial='activity';try{initial=localStorage.getItem(`auto-monitor.workspace.${task.id}`)||initial;}catch{}choose(initial);
 return {choose,openSettings(panel){choose('settings');settingsView.select(panel);}};
}

function taskSettings(root,task,id){
 const panels=[...root.children],priority=node=>node.dataset.settingsSection==='roles'?0:node.dataset.settingsSection==='runtime'?1:2;
 panels.sort((a,b)=>priority(a)-priority(b));
 const header=document.createElement('header'),title=document.createElement('h2'),global=document.createElement('button');header.className='settings-heading';title.textContent='任务设置';global.type='button';global.textContent='应用设置';global.setAttribute('aria-label','配置应用默认值');global.prepend(settingsIcon());global.addEventListener('click',()=>document.querySelector('#agent-settings').click());header.append(title,global);
 const layout=document.createElement('div'),navigation=document.createElement('nav'),content=document.createElement('div');layout.className='task-settings-layout';navigation.className='settings-sections';navigation.setAttribute('aria-label','任务设置分类');content.className='task-settings-content';
 const links=new Map();let selected=null;
 const select=panel=>{
  selected=panel;
  for(const entry of panels){entry.hidden=entry!==panel;links.get(entry)?.setAttribute('aria-pressed',String(entry===panel));}
  if(panel.tagName==='DETAILS')panel.open=true;
  try{localStorage.setItem(`auto-monitor.settings.${task.id}`,links.get(panel)?.dataset.category||'');}catch{}
 };
 for(const [index,panel]of panels.entries()){
  const summary=panel.querySelector(':scope>summary');if(!summary)continue;
  const button=document.createElement('button');button.type='button';button.textContent=summary.textContent;button.dataset.category=panel.dataset.settingsSection||summary.textContent;button.setAttribute('aria-pressed','false');panel.id=`${id}-setting-${index}`;button.setAttribute('aria-controls',panel.id);button.addEventListener('click',()=>select(panel));links.set(panel,button);navigation.append(button);content.append(panel);
 }
 root.replaceChildren(header,layout);layout.append(navigation,content);
 return {select,restore(){
  if(selected)return;
  let saved='';try{saved=localStorage.getItem(`auto-monitor.settings.${task.id}`)||'';}catch{}
  select(panels.find(panel=>links.get(panel)?.dataset.category===saved)||panels[0]);
 }};
}

const phaseNames={plan:'需求规划',coverage:'需求覆盖复核',execute:'实施与验证',review:'独立审查',recover:'异常仲裁',waiting:'等待恢复条件',done:'交付完成'};
function element(tag,className,text){const node=document.createElement(tag);if(className)node.className=className;if(text)node.textContent=text;return node;}
export function executionDashboard(task){
 const panel=element('section','execution-dashboard');panel.setAttribute('aria-label','任务执行看板');
 const feed=element('section','execution-feed'),feedHeader=element('header','execution-feed-heading'),feedTitle=element('h2',null,'执行记录'),signal=element('span','execution-signal');feedHeader.append(feedTitle,signal);
 const events=element('ol','execution-events');events.setAttribute('aria-label','任务动态');
 const empty=element('p','execution-empty','运行后在这里查看执行记录');feed.append(feedHeader,empty,events);
 const inspector=element('details','execution-inspector');inspector.setAttribute('role','region');inspector.setAttribute('aria-label','当前执行情况');const inspectorHeading=element('summary');
 const current=element('div','execution-current'),stage=element('h3'),objective=element('p');objective.dataset.userContent='';inspectorHeading.append(stage);current.append(objective);
 const meter=element('progress');meter.setAttribute('aria-label','任务交付进度');meter.max=1;meter.value=0;
 const facts=element('dl','execution-facts'),values={};
 for(const [key,title]of [['assignment','当前派单'],['calls','模型调用'],['elapsed','累计时长'],['accepted','已接收交付']]){const group=element('div'),dt=element('dt',null,title),dd=element('dd');values[key]=dd;group.append(dt,dd);facts.append(group);}
 const scene=element('ol','execution-scene'),nodes=[];scene.setAttribute('aria-label','执行阶段');
 for(const [actor,label]of task.kind==='agent'?[['Reviewer','需求规划'],['Reviewer','覆盖复核'],['Worker','实施与验证'],['Reviewer','独立审查'],['','交付']]:[['','任务'],['','命令进程'],['','输出'],['','完成']]){
  const node=element('li','execution-node'),orb=element('span','execution-orb'),name=element('strong',null,label),role=element('span','execution-node-role',actor),state=element('span','execution-node-state');orb.setAttribute('aria-hidden','true');node.append(orb,name,role,state);scene.append(node);nodes.push({node,name,role,state});
 }
 inspector.append(inspectorHeading,current,meter,facts,scene);panel.append(feed,inspector);
 const wide=matchMedia('(min-width:980px)'),resize=()=>{inspector.open=wide.matches;};resize();wide.addEventListener('change',resize);
 let lastKey=null;const snapshots=new Map(),lastOutput=new Map();
 function record(text,kind='state',timeValue=Date.now()){
  const follow=events.scrollHeight-events.scrollTop-events.clientHeight<60;
  const item=element('li',`execution-event execution-event-${kind}`),time=element('time'),message=element('span');const date=new Date(timeValue);time.dateTime=date.toISOString();time.textContent=date.toLocaleTimeString(document.documentElement.lang);message.textContent=text;if(kind==='output')message.dataset.userContent='';item.append(time,message);events.append(item);while(events.children.length>80)events.firstElementChild.remove();empty.hidden=true;
  if(follow)events.scrollTop=events.scrollHeight;
 }
 function update(next){
  const w=next.workflow,active=['Running','Pausing','Stopping'].includes(next.status),phase=w?.phase;
  panel.dataset.active=String(active);signal.textContent=active?'运行中':next.status==='Succeeded'?'已完成':next.status==='Pending'?'待运行':next.status==='Failed'?'执行受阻':next.status==='Paused'?'已暂停':'未运行';
  const accepted=(w?.deliveries||[]).filter(row=>row.kind==='accepted').length;
  const elapsed=(w?.elapsed_seconds||0)+(active&&w?.active_since?Math.max(0,Date.now()/1000-w.active_since):0),completed=next.modules.filter(m=>m.status==='Succeeded').length;
  const index=w?({plan:0,coverage:1,execute:2,review:3,recover:0,done:4}[phase]??-1):(next.status==='Succeeded'?3:active?1:-1);
  nodes[0].name.textContent=phase==='recover'?'异常仲裁':w?'需求规划':'任务';nodes[0].role.textContent=phase==='recover'?'Referee':w?'Reviewer':'';
  for(const [i,{node,state}]of nodes.entries()){
   node.dataset.state=next.status==='Succeeded'?'complete':next.status==='Pending'?'pending':i===index&&active?'active':i===index?'paused':i<index?'complete':'pending';state.textContent=node.dataset.state==='active'?'进行中':node.dataset.state==='complete'?'已完成':node.dataset.state==='paused'?'已停留':'';
   if(i===index)node.setAttribute('aria-current','step');else node.removeAttribute('aria-current');
  }
  stage.textContent=w?(phaseNames[phase]||phase||'准备任务'):active?'正在执行命令':next.status==='Succeeded'?'命令执行完成':'等待执行';
  objective.textContent=w?(w.error||w.recovery_wait?.condition||w.assignment?.objective||''):(next.modules.find(m=>m.status==='Running')?.name||next.modules[0]?.detail||'');
  values.assignment.textContent=w?.assignment?.id||'—';values.calls.textContent=w?`${w.calls} / ${w.max_agent_calls}`:'—';values.elapsed.textContent=w?`${Math.floor(elapsed/60)}分 ${Math.floor(elapsed%60)}秒`:'—';values.accepted.textContent=w?String(accepted):`${completed} / ${next.modules.length}`;
  const configured=w?.acceptance?.requirements||[],total=configured.length||next.modules.length,finished=configured.length?configured.filter(row=>row.status==='accepted').length:completed;
  meter.max=Math.max(1,total);meter.value=next.status==='Succeeded'?meter.max:finished;meter.setAttribute('aria-valuetext',`${finished} / ${total} 已完成`);
  const key=JSON.stringify([next.status,phase,w?.calls,w?.assignment?.id,w?.error,accepted]);
  if(key!==lastKey){const initial=lastKey===null;lastKey=key;if(!initial||active||next.status!=='Pending')record(`${stage.textContent}${w?.assignment?.id?' · '+w.assignment.id:''}${w?.error?' · '+w.error:''}`);}
 }
 function output(value,source='default'){
  const before=snapshots.get(source)||'';if(before===value)return;snapshots.set(source,value);
  const from=value.startsWith(before)?before.lastIndexOf('\n')+1:Math.max(0,value.length-16384);
  for(const line of value.slice(from).split('\n').slice(-80)){
   let text='';
   try{const event=JSON.parse(line),item=event.item||{};if(item.type==='agent_message')text=item.text||'';else if(item.type==='command_execution')text=item.command||'';else if(event.type==='error')text=event.message||'';}catch{if(line&&!line.startsWith('{'))text=line;}
   try{const report=JSON.parse(text);if(typeof report.summary==='string'&&report.summary.trim())text=report.summary;}catch{}
   if(!text||text===lastOutput.get(source))continue;lastOutput.set(source,text);record(text.slice(0,1500),'output');
  }
 }

 update(task);return {panel,update,output,dispose:()=>wide.removeEventListener('change',resize)};
}
