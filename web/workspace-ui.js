// Panels retain their state and listeners when users switch workspace views.
let sequence=0;
const svgNS='http://www.w3.org/2000/svg';
export function settingsIcon(){
 const svg=document.createElementNS(svgNS,'svg');svg.setAttribute('viewBox','0 0 24 24');svg.setAttribute('aria-hidden','true');
 const path=document.createElementNS(svgNS,'path');path.setAttribute('d','m9 3-.6 2.4-2 .9L4.2 6 2.8 8.5l1.6 1.8v2.4L2.8 14.5 4.2 17l2.2-.3 2 .9L9 20h3l.6-2.4 2-.9 2.2.3 1.4-2.5-1.6-1.8v-2.4l1.6-1.8L16.8 6l-2.2.3-2-.9L12 3Z');
 const circle=document.createElementNS(svgNS,'circle');circle.setAttribute('cx','10.5');circle.setAttribute('cy','11.5');circle.setAttribute('r','3');svg.append(path,circle);return svg;
}
export function workspaceTabs(page,task){
 const id=`workspace-${++sequence}`,tabs=document.createElement('nav'),body=document.createElement('div');tabs.className='workspace-tabs';tabs.setAttribute('role','tablist');tabs.setAttribute('aria-label','任务工作区');body.className='workspace-content';
 const groups=[['activity','执行'],['browser','浏览器'],['delivery','交付'],['settings','设置']],panes=new Map(),buttons=new Map();
 const choose=name=>{if(!panes.has(name))name='activity';for(const [key,pane]of panes){pane.hidden=key!==name;const button=buttons.get(key);button.setAttribute('aria-selected',String(key===name));button.tabIndex=key===name?0:-1;}page.dataset.workspaceView=name;if(name==='settings'&&!panes.get(name).dataset.visited){const role=panes.get(name).querySelector('[data-settings-section=roles]');if(role)role.open=true;panes.get(name).dataset.visited='true';}try{localStorage.setItem(`auto-monitor.workspace.${task.id}`,name);}catch{}};
 for(const [name,label]of groups){
  if(name==='requirements'&&task.kind!=='agent'||name==='browser'&&task.kind==='legacy')continue;
  const button=document.createElement('button'),pane=document.createElement('section');button.type='button';button.textContent=label;
  if(name==='settings'){button.prepend(settingsIcon());button.className='settings-tab';}
  button.id=`${id}-${name}-tab`;button.setAttribute('role','tab');button.setAttribute('aria-controls',`${id}-${name}`);pane.id=`${id}-${name}`;pane.setAttribute('role','tabpanel');pane.setAttribute('aria-labelledby',button.id);pane.dataset.workspacePane=name;panes.set(name,pane);buttons.set(name,button);
  button.addEventListener('click',()=>choose(name));button.addEventListener('keydown',event=>{if(event.isComposing||!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;event.preventDefault();const names=[...panes.keys()],index=names.indexOf(name),next=event.key==='Home'?0:event.key==='End'?names.length-1:(index+(event.key==='ArrowRight'?1:-1)+names.length)%names.length;choose(names[next]);buttons.get(names[next]).focus();});tabs.append(button);body.append(pane);
 }
 const activity=panes.get('activity'),settings=panes.get('settings');
 for(const node of [...page.children]){
  if(node.classList.contains('task-toolbar'))continue;
  if(node.classList.contains('agent-progress')){
   for(const part of [...node.children]){
    if(part.tagName==='DETAILS'){
     const name=part.querySelector(':scope>summary')?.textContent;
     const destination=part.dataset.settingsSection?'settings':name==='项目预览'?'browser':['业务交付','交付版本','需求与验收','模块与逐条需求验收'].includes(name)?'delivery':name==='需求与执行配置'?'requirements':name==='派单与审查记录'?'activity':'settings';
     panes.get(destination).append(part);
    }else if(part.tagName==='P'&&part.getAttribute('role')==='status'){part.classList.add('execution-summary');page.insertBefore(part,node);}
    else if(part.classList.contains('browser-panel'))panes.get('browser').append(part);
    else activity.append(part);
   }
   node.remove();
  }else if(node.classList.contains('panel')||node.classList.contains('empty-state')||node.classList.contains('execution-dashboard'))activity.append(node);
  else if(node.classList.contains('browser-panel'))panes.get('browser').append(node);
  else settings.append(node);
 }
 const priority=node=>node.dataset.settingsSection==='roles'?0:node.dataset.settingsSection==='runtime'?1:2;for(const panel of [...settings.children].sort((a,b)=>priority(a)-priority(b)))settings.append(panel);
 const settingsHeader=document.createElement('header'),settingsTitle=document.createElement('h2'),global=document.createElement('button');settingsHeader.className='settings-heading';settingsTitle.textContent='任务设置';global.type='button';global.textContent='应用设置';global.setAttribute('aria-label','配置应用默认值');global.prepend(settingsIcon());global.addEventListener('click',()=>document.querySelector('#agent-settings').click());settingsHeader.append(settingsTitle,global);
 const links=document.createElement('nav');links.className='settings-sections';links.setAttribute('aria-label','任务设置分类');
 for(const panel of settings.querySelectorAll(':scope>details')){
  const title=panel.querySelector(':scope>summary')?.textContent;if(!title)continue;
  const link=document.createElement('button');link.type='button';link.textContent=title;link.addEventListener('click',()=>{panel.open=true;panel.scrollIntoView({block:'start',behavior:'auto'});panel.querySelector('summary').focus({preventScroll:true});});links.append(link);
 }
 settings.prepend(settingsHeader,links);
 const dashboard=activity.querySelector('.execution-dashboard');if(dashboard)activity.prepend(dashboard);
 page.append(tabs,body);let initial='activity';try{initial=localStorage.getItem(`auto-monitor.workspace.${task.id}`)||initial;}catch{}choose(initial);
 return {choose};
}

const phaseNames={plan:'需求规划',coverage:'需求覆盖复核',execute:'实施与验证',review:'独立审查',recover:'异常仲裁',waiting:'等待恢复条件',done:'交付完成'};
export function executionDashboard(task){
 const panel=document.createElement('section');panel.className='execution-dashboard';panel.setAttribute('aria-label','任务执行看板');
 const header=document.createElement('div'),heading=document.createElement('h2'),signal=document.createElement('span');header.className='execution-heading';heading.textContent='执行现场';signal.className='execution-signal';header.append(heading,signal);
 const scene=document.createElement('div');scene.className='execution-scene';scene.style.setProperty('--execution-stages',task.kind==='agent'?'5':'4');const nodes=[];
 for(const label of task.kind==='agent'?['Reviewer','覆盖复核','Worker','Reviewer','交付']:['任务','命令进程','输出','完成']){const node=document.createElement('div'),orb=document.createElement('span'),name=document.createElement('strong'),state=document.createElement('span');node.className='execution-node';orb.className='execution-orb';orb.setAttribute('aria-hidden','true');name.textContent=label;state.className='execution-node-state';node.append(orb,name,state);scene.append(node);nodes.push({node,state,name});}
 const current=document.createElement('div'),stage=document.createElement('h3'),objective=document.createElement('p');current.className='execution-current';objective.dataset.userContent='';current.append(stage,objective);
 const meter=document.createElement('progress');meter.setAttribute('aria-label','任务交付进度');meter.max=1;meter.value=0;
 const facts=document.createElement('dl');facts.className='execution-facts';const values={};for(const [key,title] of [['assignment','当前派单'],['calls','模型调用'],['elapsed','累计时长'],['accepted','已接收交付']]){const group=document.createElement('div'),dt=document.createElement('dt'),dd=document.createElement('dd');dt.textContent=title;values[key]=dd;group.append(dt,dd);facts.append(group);}
 const events=document.createElement('ol');events.className='execution-events';events.setAttribute('aria-label','任务动态');let lastKey=null;
 panel.append(header,scene,current,meter,facts,events);
 function update(next){
  const w=next.workflow,active=['Running','Pausing','Stopping'].includes(next.status),phase=w?.phase;
  panel.dataset.active=String(active);signal.textContent=active?'实时运行':next.status==='Succeeded'?'已完成':next.status==='Pending'?'待运行':next.status==='Failed'?'执行受阻':next.status==='Paused'?'已暂停':'未运行';
  const accepted=(w?.deliveries||[]).filter(row=>row.kind==='accepted').length;
  const elapsed=(w?.elapsed_seconds||0)+(active&&w?.active_since?Math.max(0,Date.now()/1000-w.active_since):0);
  const completed=next.modules.filter(m=>m.status==='Succeeded').length;
  const index=w?({plan:0,coverage:1,execute:2,review:3,recover:0,done:4}[phase]??-1):(next.status==='Succeeded'?3:active?1:-1);
  nodes[0].name.textContent=phase==='recover'?'Referee':w?'Reviewer':'任务';
  for(const [i,{node,state}] of nodes.entries()){node.dataset.state=next.status==='Succeeded'?'complete':i===index&&active?'active':i===index?'paused':i<index?'complete':'pending';state.textContent=node.dataset.state==='active'?'进行中':node.dataset.state==='complete'?'已完成':node.dataset.state==='paused'?'已停留':'等待';}
  stage.textContent=w?(phaseNames[phase]||phase||'准备任务'):active?'正在执行命令':next.status==='Succeeded'?'命令执行完成':'等待执行';
  objective.textContent=w?.assignment?.objective||w?.error||w?.recovery_wait?.condition||next.modules.find(m=>m.status==='Running')?.name||next.modules[0]?.detail||'等待启动当前任务';
  values.assignment.textContent=w?.assignment?.id||'—';values.calls.textContent=w?`${w.calls} / ${w.max_agent_calls}`:'—';values.elapsed.textContent=`${Math.floor(elapsed/60)}分 ${Math.floor(elapsed%60)}秒`;values.accepted.textContent=w?String(accepted):`${completed} / ${next.modules.length}`;
  // Only count real accepted work. Model call budgets are not completion percentages.
  const configured=w?.acceptance?.requirements||[];
  const total=configured.length||next.modules.length;
  const finished=configured.length?configured.filter(row=>row.status==='accepted').length:completed;
  meter.max=Math.max(1,total);meter.value=next.status==='Succeeded'?meter.max:finished;meter.setAttribute('aria-valuetext',`${finished} / ${total} 已完成`);
  const key=JSON.stringify([next.status,phase,w?.calls,w?.assignment?.id,w?.error,accepted]);
  if(key!==lastKey){lastKey=key;const event=document.createElement('li'),time=document.createElement('time'),text=document.createElement('span');const now=new Date();time.dateTime=now.toISOString();time.textContent=now.toLocaleTimeString(document.documentElement.lang);text.textContent=`${signal.textContent} · ${stage.textContent}${w?.assignment?.id?' · '+w.assignment.id:''}${w?.error?' · '+w.error:''}`;event.append(time,text);events.prepend(event);while(events.children.length>12)events.lastElementChild.remove();}
 }
 update(task);let lastOutput='';
 function output(value){
  const lines=value.trim().split('\n');let text='';
  for(const line of lines.slice(-30).reverse()){
   try{const event=JSON.parse(line),item=event.item||{};if(item.type==='agent_message')text=item.text||'';else if(item.type==='command_execution')text=item.command||'';else if(event.type==='error')text=event.message||'';}catch{if(line&&!line.startsWith('{'))text=line;}
   if(text)break;
  }
  if(!text||text===lastOutput)return;lastOutput=text;
  const item=document.createElement('li'),time=document.createElement('time'),message=document.createElement('span'),now=new Date();time.dateTime=now.toISOString();time.textContent=now.toLocaleTimeString(document.documentElement.lang);message.textContent=text.slice(0,500);message.dataset.userContent='';item.append(time,message);events.prepend(item);while(events.children.length>12)events.lastElementChild.remove();
 }
 return {panel,update,output};
}
