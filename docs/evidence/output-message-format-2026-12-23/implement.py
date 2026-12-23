from pathlib import Path
p=Path('web/workspace-ui.js');s=p.read_text();s=s.replace('function commandRecord(item,event,previous={}){\n return null;\n}', '''function commandRecord(item,event,previous={}){
 const data={...previous};
 for(const key of ['command','aggregated_output','status','exit_code'])if(Object.hasOwn(item,key))data[key]=item[key];
 if(!Object.hasOwn(item,'status')){
  const implied={'item.started':'in_progress','item.completed':'completed','item.failed':'failed'}[event.type];
  if(implied)data.status=implied;
 }
 const code=typeof data.exit_code==='number'&&Number.isFinite(data.exit_code)?data.exit_code:null;
 const rawStatus=String(data.status??'');
 const status=code!==null&&code!==0||rawStatus==='failed'?'failed':['interrupted','cancelled'].includes(rawStatus)?'interrupted':rawStatus==='completed'||code===0?'completed':rawStatus==='in_progress'?'in_progress':'unknown';
 return {...data,command:String(data.command??''),aggregated_output:String(data.aggregated_output??''),rawStatus,toolStatus:status,code,label:{in_progress:'执行中',completed:'成功',failed:'失败',interrupted:'中断',unknown:'状态未知'}[status]};
}''')
s=s.replace(" const snapshots=new Map(),lastOutput=new Map(),acceptedDeliveries=new Set();", " const snapshots=new Map(),lastOutput=new Map(),acceptedDeliveries=new Set();\n const commandEntries=new Map(),scopes=new Map();")
s=s.replace("  summary.textContent=text.replace(/\\s+/g,' ').slice(0,160);summary.dataset.userContent='';", "  const preview=text.replace(/\\s+/g,' ');summary.textContent=preview.slice(0,160)+(preview.length>160?'…':'');summary.dataset.userContent='';")
s=s.replace("  item.append(metadata,disclosure);events.insertBefore(item,errorItem);while(events.childElementCount>81)events.firstElementChild.remove();empty.hidden=true;\n  follower.refresh();", """  item.append(metadata,disclosure);events.insertBefore(item,errorItem);
  while(events.childElementCount>81){
   const removed=events.firstElementChild;removed.remove();
   for(const [key,entry]of commandEntries)if(entry.item===removed)commandEntries.delete(key);
  }
  empty.hidden=true;follower.refresh();return {item,disclosure,summary};""")
s=s.replace("  const from=value.startsWith(before)?before.lastIndexOf('\\n')+1:0;", """  const incremental=value.startsWith(before);
  if(!incremental){for(const [key,entry]of commandEntries)if(entry.source===source)commandEntries.delete(key);scopes.delete(source);}
  const from=incremental?before.lastIndexOf('\\n')+1:0;
  let offset=from;""")
s=s.replace("  for(const line of agent?lines:lines.slice(-80)){\n   let event,text='',report;", """  const selected=agent?lines:lines.slice(-80);if(!agent)offset+=lines.slice(0,Math.max(0,lines.length-80)).reduce((sum,line)=>sum+line.length+1,0);
  for(const line of selected){
   const lineOffset=offset;offset+=line.length+1;
   let event,text='',report;""")
s=s.replace("   const item=event?.item;", """   if(['thread.started','turn.started'].includes(event?.type)){scopes.set(source,event.type+':'+lineOffset);continue;}
   const item=event?.item;
   if(item?.type==='command_execution'){
    const key=JSON.stringify([source,scopes.get(source)||'default',typeof item.id==='string'&&item.id?item.id:lineOffset]);
    let entry=commandEntries.get(key);
    const data=commandRecord(item,event,entry?.data);
    if(entry&&JSON.stringify(data)===JSON.stringify(entry.data))continue;
    if(!entry){
     const row=record('','output'),state=element('p','execution-command-status'),command=element('pre'),output=element('pre'),exit=element('p'),rawState=element('p');
     command.setAttribute('aria-label','命令或操作');output.setAttribute('aria-label','执行输出');command.tabIndex=output.tabIndex=0;
     row.item.classList.add('execution-command');row.disclosure.replaceChildren(row.summary,state,command,output,exit,rawState);
     entry={...row,state,command,output,exit,rawState,source};commandEntries.set(key,entry);
    }
    entry.data=data;entry.item.dataset.toolStatus=data.toolStatus;
    const first=data.command.split('\\n')[0],preview=first.slice(0,160)+(data.command.includes('\\n')||first.length>160?'…':'');
    const title=data.label+' · Shell'+(preview?' · '+preview:'');if(entry.summary.textContent!==title)entry.summary.textContent=title;
    if(entry.state.textContent!==data.label)entry.state.textContent=data.label;
    for(const [node,text]of [[entry.command,data.command],[entry.output,data.aggregated_output]]){
     if(node.textContent!==text){const position=node.scrollTop;node.textContent=text;node.scrollTop=position;}node.hidden=!text;
    }
    const exit=data.code===null?'':'退出码：'+data.code;if(entry.exit.textContent!==exit)entry.exit.textContent=exit;entry.exit.hidden=data.code===null;
    const raw=data.toolStatus==='unknown'&&data.rawStatus?'原始状态：'+data.rawStatus:'';if(entry.rawState.textContent!==raw)entry.rawState.textContent=raw;entry.rawState.hidden=!raw;
    follower.refresh();continue;
   }""")
s='\n'.join('   }' if "}else if(item?.type==='command_execution')text=" in line else line for line in s.split('\n'))
s=s.replace("record(text.slice(0,16384),'conclusion'", "record(text,'conclusion'").replace("record(text.slice(0,16384),'output')", "record(text,'output')")
p.write_text(s)
p=Path('web/style.css');s=p.read_text()+'''
.execution-process .execution-event>details>summary {font-size:12px;line-height:1.8;color:var(--text);}
.execution-command pre {white-space:pre-wrap;overflow-wrap:anywhere;max-height:240px;overflow:auto;overscroll-behavior:auto;padding:8px;background:var(--surface);font:11px/1.7 var(--mono);}
.execution-command pre:focus-visible {outline:2px solid var(--accent);outline-offset:2px;}
.execution-command-status {margin:8px 0 4px;color:var(--muted);font-size:12px;}
.execution-command[data-tool-status="failed"]>details>summary,.execution-command[data-tool-status="failed"] .execution-command-status {color:var(--danger-text);}
''';p.write_text(s)
