// Embedded only in desktop-acceptance builds; normal production has no test reporting command.
const invoke=(command,args={})=>window.__TAURI__.core.invoke(command,args);
const wait=async check=>{const end=Date.now()+45000;while(Date.now()<end){const value=await check();if(value)return value;await new Promise(r=>setTimeout(r,80));}throw Error('Desktop upgrade UI timed out');};
(async()=>{
 await wait(()=>document.querySelector('#create-form [name="worker-provider"]')&&!document.querySelector('.loading'));
 let tasks=await invoke('list_tasks');const task=tasks.find(row=>row.name==='升级前保存的任务');if(!task)throw Error('Saved task missing from desktop IPC');
 const entry=document.querySelector(`[data-task-id="${task.id}"]`);if(!entry)throw Error('Saved task missing from visible task list');entry.click();
 await wait(()=>document.querySelector('.task-page')?.getClientRects().length);
 if(task.status!=='Succeeded'){
  const button=[...document.querySelectorAll('.task-actions button')].find(node=>node.dataset.action==='start'&&!node.disabled&&!node.hidden);
  if(!button)throw Error('Run action unavailable in real WebView');button.click();
 }
 tasks=await wait(async()=>{const tasks=await invoke('list_tasks');return tasks.some(row=>row.id===task.id&&row.status==='Succeeded')&&tasks;});
 await wait(()=>document.querySelector('.stdout')?.textContent.includes('desktop-upgrade-command'));
 // The production IPC readiness handshake is independent of this test report.
 await invoke('acceptance_report',{result:{passed:true,observed:['saved task visible','real WebView run action','actual command output','IPC persisted state'],task_id:task.id,status:'Succeeded',tasks:tasks.map(row=>({id:row.id,name:row.name,status:row.status}))}});
})().catch(async error=>{await invoke('acceptance_report',{result:{passed:false,error:String(error.stack||error)}});});
