// AM-CONTRACT SCROLL_FOLLOW: SCROLL1/PRESERVE1：followLatest输入内容target和可选scrollTarget解析器（默认原target，null表示无控制权），输出button/refresh/dispose；观察原内容，捕获实际滚动目标，refresh及rAF均复查当前目标/可见性/跟随状态，无控制权不写；手动暂停保留，dispose取消帧并对称清理监听，不改业务数据。
export function moduleHistory(taskId, moduleId, transport, report) {
  const root=document.createElement("details");root.className="module-history";
  const title=document.createElement("summary");title.textContent="历史与完整日志";root.append(title);
  const form=document.createElement("form");
  const label=document.createElement("label");label.textContent="执行记录";
  const select=document.createElement("select");select.setAttribute("aria-label","日志执行记录");label.append(select);
  const preview=document.createElement("pre");preview.className="workflow-detail";preview.tabIndex=0;
  const more=document.createElement("button");more.type="button";more.textContent="加载后续";
  const save=document.createElement("button");save.type="submit";save.textContent="下载完整日志";
  const destination=document.createElement("input");destination.name="destination";destination.setAttribute("aria-label","导出日志绝对路径");destination.placeholder="导出文件绝对路径";
  destination.hidden=Boolean(transport.logDownloadUrl);destination.required=!destination.hidden;
  let discarded=null;let offset=0;let decoder=new TextDecoder();
  const selected=()=>{const [attempt,stream]=select.value.split(".");return {attempt:Number(attempt),stream};};
  async function load(reset){
    if(!select.value)return;
    if(reset){discarded=null;offset=0;decoder=new TextDecoder();preview.textContent="";}
    const value=await transport.taskOperation(taskId,"read-log",{module_id:moduleId,...selected(),offset,...(discarded===null?{}:{discarded_bytes:discarded})});
    if(value.reset_required){decoder=new TextDecoder();preview.textContent="";}discarded=value.discarded_bytes;save.textContent=discarded?"下载保留日志":"下载完整日志";preview.setAttribute("aria-label",discarded?`日志前部已清理 ${discarded} B`:"日志内容");
    preview.textContent+=decoder.decode(new Uint8Array(value.bytes),{stream:!value.eof});offset=value.next_offset;more.disabled=value.eof;
  }
  root.addEventListener("toggle",async()=>{
    if(!root.open)return;
    try{
      const value=await transport.taskOperation(taskId,"log-history",{module_id:moduleId});select.replaceChildren();
      for(const file of value.files.filter((file)=>/^\d+\.(stdout|stderr)$/.test(file.file)).sort((a,b)=>Number(b.file.split(".")[0])-Number(a.file.split(".")[0]))){
        const option=document.createElement("option");option.value=file.file;option.textContent=`第 ${file.file.split(".")[0]} 次 · ${file.file.split(".")[1]} · ${file.bytes} B${file.discarded_bytes?` · 已裁剪 ${file.discarded_bytes} B`:""}`;select.append(option);
      }
      await load(true);
    }catch(error){report(error);}
  });
  select.addEventListener("change",()=>{void load(true).catch(report);});more.addEventListener("click",()=>{void load(false).catch(report);});
  form.addEventListener("submit",async(event)=>{
    event.preventDefault();if(!select.value)return;
    if(transport.logDownloadUrl){const link=document.createElement("a");link.href=transport.logDownloadUrl(taskId,moduleId,selected().attempt,selected().stream);link.download="";link.click();}
    else{try{await transport.taskOperation(taskId,"export-log",{module_id:moduleId,...selected(),destination:destination.value});}catch(error){report(error);}}
  });
  form.append(label,destination,save);root.append(form,preview,more);return root;
}

// Follow appended output only while the user remains at the end. No polling.
export function followLatest(target, label, { nested = false, onChange = () => {}, scrollTarget = () => target } = {}) {
 const button = document.createElement('button');
 button.type = 'button';
 button.className = 'log-tail-follow';
 button.textContent = '跟随最新';
 button.setAttribute('aria-label', `${label}：跟随最新`);
 button.setAttribute('aria-pressed', 'true');
 let following = true;
 let explicitlyPaused = false;
 let frame = null;
 let disposed = false;
 const shown = () => !disposed && !document.hidden && target.isConnected
  && !target.closest('[hidden]') && target.getClientRects().length > 0;

 function setFollowing(value) {
  if (following === value) return;
  following = value;
  button.setAttribute('aria-pressed', String(value));
  onChange(value);
 }

 function refresh() {
  if (frame !== null || !following || !shown() || !scrollTarget()) return;
  frame = requestAnimationFrame(() => {
   frame = null;
   const container = scrollTarget();
   if (following && shown() && container) container.scrollTop = container.scrollHeight;
  });
 }

 function scroll(event) {
  const container = scrollTarget();
  if (event.target !== container || explicitlyPaused || frame !== null || !shown()) return;
  setFollowing(container.scrollHeight - container.scrollTop - container.clientHeight < 32);
 }

 function toggle(value) {
  explicitlyPaused = !value;
  setFollowing(value);
  refresh();
 }

 function change(event) {
  if (nested && event.target.matches?.('.log-follow input')) toggle(event.target.checked);
 }

 button.addEventListener('click', () => toggle(!following));
 target.addEventListener('change', change);
 document.addEventListener('scroll', scroll, true);
 document.addEventListener('visibilitychange', refresh);
 const observer = new MutationObserver(refresh);
 observer.observe(target, { childList: true, characterData: true, subtree: true });
 return {
  button, refresh,
  dispose() {
   disposed = true;
   if (frame !== null) cancelAnimationFrame(frame);
   observer.disconnect();
   target.removeEventListener('change', change);
   document.removeEventListener('scroll', scroll, true);
   document.removeEventListener('visibilitychange', refresh);
  }
 };
}
