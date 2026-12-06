// Existing panels keep their state and listeners; tabs only organize where users work.
let sequence=0;
export function workspaceTabs(page,task){
 const id=`workspace-${++sequence}`,tabs=document.createElement('nav'),body=document.createElement('div');tabs.className='workspace-tabs';tabs.setAttribute('role','tablist');tabs.setAttribute('aria-label','任务工作区');body.className='workspace-content';
 const groups=[['activity','执行'],['browser','浏览器'],['delivery','交付'],['requirements','需求'],['settings','设置']];const panes=new Map(),buttons=new Map();
 const choose=name=>{if(!panes.has(name))name='activity';for(const [key,pane]of panes){pane.hidden=key!==name;const button=buttons.get(key);button.setAttribute('aria-selected',String(key===name));button.tabIndex=key===name?0:-1;}page.dataset.workspaceView=name;try{localStorage.setItem(`auto-monitor.workspace.${task.id}`,name);}catch{}page.dispatchEvent(new CustomEvent('workspace-view',{detail:name}));};
 for(const [name,label]of groups){if(name==='requirements'&&task.kind!=='agent')continue;if(name==='browser'&&task.kind==='legacy')continue;const button=document.createElement('button'),pane=document.createElement('section');button.type='button';button.textContent=label;button.id=`${id}-${name}-tab`;button.setAttribute('role','tab');button.setAttribute('aria-controls',`${id}-${name}`);pane.id=`${id}-${name}`;pane.setAttribute('role','tabpanel');pane.setAttribute('aria-labelledby',button.id);pane.dataset.workspacePane=name;panes.set(name,pane);buttons.set(name,button);button.addEventListener('click',()=>choose(name));button.addEventListener('keydown',event=>{if(!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;event.preventDefault();const names=[...panes.keys()],index=names.indexOf(name);const next=event.key==='Home'?0:event.key==='End'?names.length-1:(index+(event.key==='ArrowRight'?1:-1)+names.length)%names.length;choose(names[next]);buttons.get(names[next]).focus();});tabs.append(button);body.append(pane);}
 const activity=panes.get('activity'),settings=panes.get('settings');
 for(const node of [...page.children]){if(node.classList.contains('task-toolbar'))continue;
  if(node.classList.contains('agent-progress')){
   for(const part of [...node.children]){if(part.tagName==='DETAILS'){const name=part.querySelector(':scope>summary')?.textContent;const destination=name==='项目预览'?'browser':name==='业务交付'||name==='交付版本'||name==='需求与验收'||name==='模块与逐条需求验收'?'delivery':name==='需求与执行配置'?'requirements':name==='派单与审查记录'?'activity':'settings';panes.get(destination).append(part);}else if(part.classList.contains('browser-panel'))panes.get('browser').append(part);else if(!(part.tagName==='P'&&part.getAttribute('role')==='status'))activity.append(part);}
   // Current role/stage remains visible above the tabs while other content switches.
  }else if(node.classList.contains('panel')||node.classList.contains('empty-state'))activity.append(node);
  else if(node.classList.contains('browser-panel'))panes.get('browser').append(node);
  else settings.append(node);
 }
 // The delivery panel owns its own disclosure and lazy evidence loading.
 page.append(tabs,body);let initial='activity';try{initial=localStorage.getItem(`auto-monitor.workspace.${task.id}`)||initial;}catch{}choose(initial);
 return {choose};
}
