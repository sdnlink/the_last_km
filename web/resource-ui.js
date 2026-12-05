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
