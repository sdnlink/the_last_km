export const executionFields=[
 ['turn_timeout_seconds','单轮时限（秒，0 为不限）','number','1800'],
 ['idle_timeout_seconds','空闲时限（秒，0 为不限）','number','900'],
 ['network_retry_seconds','网络重试时限（秒，0 为不限）','number','120'],
 ['retry_delay_seconds','传输失败重试间隔（秒）','number','5'],
 ['max_output_mb','单轮输出上限（MB）','number','8'],
];
export function configureExecutionFields(root){for(const [name] of executionFields){const field=root.querySelector(`[name="${name}"]`);field.min=name==='max_output_mb'?String(1/1024):'0';field.max=String(name==='max_output_mb'?64:name==='retry_delay_seconds'?60:name==='network_retry_seconds'?86400:604800);field.step=name==='max_output_mb'?String(1/1048576):'1';}}
export function executionInput(form){return Object.fromEntries(executionFields.map(([name])=>[name==='max_output_mb'?'max_output_bytes':name,Number(form.elements.namedItem(name).value)*(name==='max_output_mb'?1048576:1)]));}
export function executionCreation(root){for(const [name,title,,value] of executionFields){const label=document.createElement('label'),input=document.createElement('input');label.textContent=title;input.name=name;input.type='number';input.defaultValue=value;input.required=true;input.disabled=true;label.append(input);root.append(label);}configureExecutionFields(root);}
export function diagnosticPanel(transport,taskId){
 const panel=document.createElement('details'),summary=document.createElement('summary'),button=document.createElement('button'),body=document.createElement('div'),error=document.createElement('p');summary.textContent='环境诊断';button.textContent='检查运行环境';button.type='button';body.className='diagnostic-results';error.setAttribute('role','alert');error.hidden=true;panel.className='diagnostic-panel';panel.append(summary,button,body,error);
 let busy=false;button.addEventListener('click',async()=>{if(busy)return;busy=true;button.disabled=true;error.hidden=true;try{const result=await(taskId?transport.taskOperation(taskId,'doctor'):transport.serviceOperation('doctor'));body.replaceChildren();const time=document.createElement('time'),date=new Date(result.observed_at*1000);time.dateTime=date.toISOString();time.textContent=date.toLocaleString(document.documentElement.lang);body.append(time);
  const list=document.createElement('dl');for(const row of result.checks){const term=document.createElement('dt'),detail=document.createElement('dd');term.textContent=row.title;const status={ok:'已发现',missing:'缺少',optional_missing:'按需准备',limited:'能力受限',not_checked:'未实测'}[row.status]||row.status;detail.textContent=`${status} · ${row.detail}`;detail.dataset.userContent='';list.append(term,detail);}body.append(list);
  for(const role of result.roles){const row=document.createElement('p');row.textContent=`${role.role} · ${({configured:'已配置',found:'已发现',missing:'缺少'})[role.status]||(role.available?'已发现':'缺少')} · ${role.execution_scope}`;body.append(row);}
  if(result.settings_error){const problem=document.createElement('p');problem.setAttribute('role','alert');problem.textContent=result.settings_error;body.append(problem);}
  const unverified=document.createElement('details'),title=document.createElement('summary'),items=document.createElement('ul');title.textContent='尚未验证';for(const value of result.unverified){const item=document.createElement('li');item.textContent=value;items.append(item);}unverified.append(title,items);body.append(unverified);
 }catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;}finally{busy=false;button.disabled=false;}});return panel;
}
