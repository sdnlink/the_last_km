// The same MB fields feed task creation and idle-task budget updates.
export const resourceFields=[
  ['memory_mb','单进程内存上限（MB，0 为不限）','number','0'],
  ['file_size_mb','单文件上限（MB，0 为不限）','number','0'],
  ['max_history_mb','Git 历史上限（MB，0 为不限）','number','0'],
  ['max_agent_state_mb','本机会话库上限（MB，0 为不限）','number','0'],
  ['max_shared_cache_mb','共享编译缓存上限（MB，0 为不限）','number','0'],
];
export function configureResourceFields(root){for(const [name] of resourceFields){const field=root.querySelector(`[name="${name}"]`);if(field){field.min='0';field.max='1048576';field.step='1';field.required=false;}}}
export function resourceInput(form){return Object.fromEntries(resourceFields.map(([name])=>[name,Number(form.elements.namedItem(name).value)]));}
export function resourceCreation(root){
  for(const [name,title] of resourceFields){const label=document.createElement('label'),input=document.createElement('input');label.textContent=title;input.name=name;input.type='number';input.defaultValue='0';input.disabled=true;label.append(input);root.append(label);}configureResourceFields(root);
}
export function resourcePanel(task,transport){
  const panel=document.createElement('details'),summary=document.createElement('summary'),refresh=document.createElement('button'),body=document.createElement('div'),error=document.createElement('p'),timestamp=document.createElement('time');
  summary.textContent='资源配额';refresh.textContent='刷新资源统计';refresh.type='button';error.setAttribute('role','alert');error.hidden=true;timestamp.hidden=true;body.className='resource-observations';panel.append(summary,refresh,timestamp,body,error);
  let loaded=false,busy=false,latest=null,limits={};
  const mb=value=>(value/1048576).toLocaleString(document.documentElement.lang,{maximumFractionDigits:2});
  function render(snapshot){
    if(!snapshot)return;latest=snapshot;loaded=true;body.replaceChildren();
    timestamp.hidden=!snapshot.observed_at;if(!timestamp.hidden){const date=new Date(snapshot.observed_at*1000);timestamp.dateTime=date.toISOString();timestamp.textContent=date.toLocaleString(document.documentElement.lang);}
    for(const [key,title,field] of [['history','Git 历史','max_history_mb'],['agent_state','本机会话库','max_agent_state_mb'],['shared_cache','共享编译缓存','max_shared_cache_mb']]){
      const row=document.createElement('section'),heading=document.createElement('h3'),amount=document.createElement('p');heading.textContent=title;const value=snapshot[key];
      amount.textContent=value?value.complete?`${mb(value.bytes)} MB`:`${mb(value.bytes)} MB（统计不完整）`:'尚未统计';
      if(limits[field])amount.textContent+=` / ${limits[field]} MB`;row.append(heading,amount);
      if(value){const paths=document.createElement('details'),title=document.createElement('summary'),list=document.createElement('ul');title.textContent='共享目录';for(const path of value.roots||[]){const item=document.createElement('li'),code=document.createElement('code');code.textContent=path;item.append(code);list.append(item);}paths.append(title,list);row.append(paths);for(const message of value.errors||[]){const line=document.createElement('p');line.textContent=message;row.append(line);}}
      body.append(row);
    }
  }
  async function update(){if(busy)return;busy=true;refresh.disabled=true;error.hidden=true;body.setAttribute('aria-busy','true');try{render(await transport.taskOperation(task.id,'resource-usage'));}catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;}finally{busy=false;refresh.disabled=false;body.removeAttribute('aria-busy');}}
  refresh.addEventListener('click',()=>void update());panel.addEventListener('toggle',()=>{if(panel.open&&!loaded)void update();});
  panel.update=workflow=>{const changed=resourceFields.some(([key])=>limits[key]!==workflow[key]);limits=workflow;const value=workflow.resource_usage;if(value&&(!latest||value.observed_at>latest.observed_at||value.fingerprint!==latest.fingerprint||changed))render(value);};
  return panel;
}

export function runtimeResourcesPanel(transport,report){
 const panel=document.createElement('section'),refresh=document.createElement('button'),body=document.createElement('div');refresh.type='button';refresh.textContent='资源使用';panel.append(refresh,body);let busy=false;
 const mb=value=>value==null?'未采集':`${(value/1048576).toFixed(1)} MB`;
 const percent=value=>value==null?'等待采样':`${value.toFixed(1)}%`;
 const paragraph=parts=>{const row=document.createElement('p');for(const [index,text] of parts.entries()){if(index)row.append(' · ');const item=document.createElement('span');item.textContent=text;row.append(item);}return row;};
 refresh.addEventListener('click',async()=>{if(busy)return;busy=true;refresh.disabled=true;try{
  const data=await transport.serviceOperation('resources');body.replaceChildren();
  const time=document.createElement('time');time.dateTime=new Date(data.observed_at*1000).toISOString();time.textContent=new Date(data.observed_at*1000).toLocaleString(document.documentElement.lang);
  const memory=paragraph([`进程内存 ${mb(data.process_rss_bytes)}`,`执行数据 ${mb(data.data_bytes)}${data.data_storage?.complete?'':'（统计不完整）'}`,`系统可用内存 ${mb(data.system_memory?.MemAvailable)}`]);memory.setAttribute('role','status');
  const cpu=paragraph([`系统 CPU ${percent(data.system_cpu_percent)}`,`进程树 CPU ${percent(data.tree_cpu_percent)}`,`进程树内存 ${mb(data.tree_rss_bytes)}`,`磁盘可用 ${mb(data.disk?.available_bytes)}`]);
  body.append(time,memory,cpu);
  const shell=document.createElement('div'),table=document.createElement('table'),head=document.createElement('thead'),header=document.createElement('tr'),rows=document.createElement('tbody');shell.className='table-shell';table.setAttribute('aria-label','运行进程树');
  for(const text of ['PID','父进程','程序','CPU','内存']){const cell=document.createElement('th');cell.scope='col';cell.textContent=text;header.append(cell);}head.append(header);
  for(const process of data.processes||[]){const row=document.createElement('tr');for(const text of [process.pid,process.parent_pid,process.name,percent(process.cpu_percent),mb(process.rss_bytes)]){const cell=document.createElement('td');cell.textContent=text;row.append(cell);}rows.append(row);}table.append(head,rows);shell.append(table);body.append(shell);
  for(const text of [...(data.errors||[]),...(data.data_storage?.errors||[])]){const error=document.createElement('p');error.textContent=text;body.append(error);}
 }catch(error){report(error);}finally{busy=false;refresh.disabled=false;}});return panel;
}
