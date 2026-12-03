import {api} from './core.js';
import {escape,recordTime} from './ui.js';
import {i18n} from './i18n.js';

const accept='.png,.jpg,.jpeg,.webp,.gif,.pdf,.docx,.pptx,.xlsx,.txt,.md,.csv,.json,.yaml,.yml,.log,.rst';
const widgets=new WeakMap();
const storageKey=key=>'auto-monitor-attachments-'+key;
const load=key=>{try{const rows=JSON.parse(localStorage.getItem(storageKey(key))||'[]');return Array.isArray(rows)?rows.slice(0,8):[];}catch{return [];}};
const save=(key,rows)=>{try{if(rows.length)localStorage.setItem(storageKey(key),JSON.stringify(rows));else localStorage.removeItem(storageKey(key));}catch{}};
const read=file=>new Promise((resolve,reject)=>{const reader=new FileReader();reader.onload=()=>resolve(String(reader.result).split(',')[1]);reader.onerror=()=>reject(new Error(i18n('文件读取失败，请重新选择')));reader.readAsDataURL(file);});
export function clearAttachmentDraft(key,ids){if(ids.length)save(key,load(key).filter(row=>!ids.includes(row.id)));}

export function attachmentLinks(rows=[],taskId='') {
  return rows.length?`<ul class="attachment-history">${rows.map(row=>`<li><a href="/api/tasks/${encodeURIComponent(taskId)}/attachment?id=${encodeURIComponent(row.id)}" download="${escape(row.name)}">${escape(row.name)}</a> · ${recordTime(row.at)}</li>`).join('')}</ul>`:'';
}

export function attachmentInput(container,textarea,key,{hasSaved=()=>false}={}) {
  if(!container)return {ids:()=>[],clear(){},sync(){},busy:()=>false,has:()=>false};
  let widget=widgets.get(container);
  if(widget){widget.scope(key);return widget;}
  let scope=key,rows=load(key),uploading=false,error='',generation=0;
  container.innerHTML=`<label>${i18n('上传图片或需求文档')}<input type="file" multiple accept="${accept}" aria-label="${i18n('上传图片或需求文档')}"></label><p class="form-hint">${i18n('每次最多 8 个文件，单个不超过 10 MiB。支持图片、PDF、Word、PowerPoint、Excel 和文本。可只上传附件；图片由 AI 在任务规划时识别。')}</p><div class="attachment-list" aria-live="polite"></div><p class="form-error" role="alert" hidden></p>`;
  const input=container.querySelector('input'),list=container.querySelector('.attachment-list'),alert=container.querySelector('[role="alert"]');
  function render(){
    textarea.required=!rows.length&&!uploading&&!hasSaved();input.disabled=uploading;
    alert.hidden=!error;alert.textContent=error;
    list.innerHTML=rows.map(row=>`<article><div><strong>${escape(row.name)}</strong> · ${(row.size/1024/1024).toFixed(2)} MiB <button type="button" class="button secondary small-button" data-remove-attachment="${escape(row.id)}" ${uploading?'disabled':''}>${i18n('移除')}</button></div><p>${escape(row.note||i18n('已提取文档文字，提交后将作为需求交给 AI。'))}</p>${row.preview?`<details><summary>${i18n('查看识别文字预览')}</summary><pre class="requirement-text">${escape(row.preview)}</pre></details>`:''}</article>`).join('')+(uploading?`<p role="status">${i18n('正在上传并读取文件，请稍候…')}</p>`:'');
  }
  input.addEventListener('change',async()=>{
    if(uploading)return;
    const files=[...input.files],originalScope=scope,seq=generation;
    if(rows.length+files.length>8){error=i18n('每次最多上传 8 个文件');render();input.value='';return;}
    if(files.some(file=>!file.size||file.size>10*1024*1024)){error=i18n('文件为空或超过 10 MiB，请重新选择');render();input.value='';return;}
    uploading=true;error='';render();
    try{
      for(const file of files){
        const content=await read(file);
        const row=await api('/api/attachments',{name:file.name,content},{timeoutMs:120000});
        // Closing a dialog or switching tasks must never attach this file to
        // the new task. Keep the finished upload in its original draft.
        if(seq!==generation){const previous=scope===originalScope?rows:load(originalScope);if(previous.length<8){const updated=[...previous,row];save(originalScope,updated);if(scope===originalScope){rows=updated;render();}}continue;}
        rows.push(row);save(scope,rows);render();
      }
    }catch(exc){if(seq===generation)error=exc.message;}
    finally{uploading=false;input.value='';render();}
  });
  list.addEventListener('click',event=>{const button=event.target.closest('[data-remove-attachment]');if(!button||uploading)return;rows=rows.filter(row=>row.id!==button.dataset.removeAttachment);save(scope,rows);render();});
  widget={ids:()=>rows.map(row=>row.id),has:()=>rows.length>0,busy:()=>uploading,sync:render,
    scope(next){if(next!==scope){generation++;scope=next;rows=load(scope);error='';render();}},
    clear(ids=rows.map(row=>row.id)){rows=rows.filter(row=>!ids.includes(row.id));save(scope,rows);render();}};
  widgets.set(container,widget);render();return widget;
}
