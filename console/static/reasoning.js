import {i18n} from './i18n.js';
export const effortFields=['reasoning_effort','reviewer_reasoning_effort','referee_reasoning_effort'];
export function reasoningChoices(form,{worker,reviewer,values={},resume=false}={}) {
  for(const key of effortFields){
    const field=form.elements[key];if(!field)continue;
    const provider=key==='reasoning_effort'?worker:reviewer;
    if(Object.hasOwn(values,key))field.value=values[key];
    const supported=provider==='codex';
    for(const option of field.options||[])option.disabled=!!option.value&&option.value!=='inherit'&&!supported;
    if(!supported&&field.value&&field.value!=='inherit')field.value=resume?'inherit':'';
    field.title=supported?i18n('模型和网关必须支持所选推理强度'):i18n('此执行器暂不支持单独配置推理强度');
  }
}
export function reasoningPayload(data,{resume=false}={}) {
  for(const key of effortFields)if(key in data){
    if(resume&&data[key]==='inherit')delete data[key];
    else if(!['','low','medium','high','xhigh'].includes(data[key]))throw new Error(i18n('推理强度选项无效'));
  }
  return data;
}
