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
