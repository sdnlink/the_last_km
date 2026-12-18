// AM-CONTRACT DISC1: 刷新应用设置时同步安全连接状态；不覆盖用户显式连接选择、模型或路径。 验收：UI2
// Resolve the selected CLI without running it; keep paths explicitly entered by the user.
const catalogRoots=new Set();let catalogEventsBound=false;
function refreshVisibleCatalogs(){for(const root of catalogRoots){if(!root.isConnected){catalogRoots.delete(root);continue;}if(root.getClientRects().length)void root.refreshRoleModels();}}
export function installRoleDiscovery(root,transport){
 if(root.discoverRolePrograms)return;
 const actions=document.createElement('div');actions.className='role-discovery-actions';
 const button=document.createElement('button');button.type='button';button.textContent='自动识别执行器';actions.append(button);const advanced=root.querySelector('.role-options');if(advanced)advanced.insertBefore(actions,advanced.querySelector('.role-advanced-grid'));else root.prepend(actions);
 const roles=['worker','reviewer','referee'];let serial=0,pending=0;
 const modelsButton=document.createElement('button'),modelsStatus=document.createElement('span');modelsButton.type='button';modelsButton.textContent='刷新模型与推理强度';modelsStatus.setAttribute('role','status');actions.append(modelsButton,modelsStatus);let modelSerial=0;
 root.refreshRoleModels=async()=>{const ticket=++modelSerial;modelsButton.disabled=true;modelsStatus.textContent='正在读取模型目录…';try{const result=await transport.serviceOperation('config');if(ticket!==modelSerial||!root.isConnected)return;root.applyRoleModelCatalog?.(result.agent_catalog);modelsStatus.textContent='模型目录已更新';}catch(error){if(ticket===modelSerial){root.applyRoleModelCatalog?.({models:{},paseo_backends:[]});modelsStatus.textContent='读取模型目录失败：'+(error.message||String(error));}}finally{if(ticket===modelSerial)modelsButton.disabled=false;}};
 modelsButton.addEventListener('click',()=>void root.refreshRoleModels());
 catalogRoots.add(root);if(!catalogEventsBound){catalogEventsBound=true;window.addEventListener('focus',refreshVisibleCatalogs);document.addEventListener('agent-settings-saved',refreshVisibleCatalogs);}

 const field=(role,name)=>root.querySelector(`[name="${role}-${name}"]`);
 function message(role,text){const status=field(role,'program').parentElement.querySelector('[data-role-discovery]');status.textContent=text;status.hidden=!text||field(role,'provider').value==='mcp';}
 for(const role of roles){
  const input=field(role,'program'),status=document.createElement('span');input.setAttribute('aria-label','执行器绝对路径');status.dataset.roleDiscovery=role;status.setAttribute('role','status');status.hidden=true;input.parentElement.append(status);
  input.addEventListener('input',()=>{input.dataset.userEdited='true';input.setCustomValidity('');message(role,'');});
 }
 root.resetRoleDiscovery=()=>{serial++;for(const role of roles){const input=field(role,'program');delete input.dataset.userEdited;delete input.dataset.autoValue;delete field(role,'provider').dataset.userSelected;input.setCustomValidity('');message(role,'');}};
 root.discoverRolePrograms=async({defaults=false,role:requested=null}={})=>{
  if(root.providerDiscoveryApplying)return;
  const ticket=++serial;pending++;button.disabled=true;
  const snapshots=Object.fromEntries(roles.map(role=>[role,{provider:field(role,'provider').value,program:field(role,'program').value}]));
  for(const role of roles.filter(role=>!requested||role===requested))if(!field(role,'program').value&&field(role,'provider').value!=='mcp'){
   message(role,'正在识别执行器…');if(field(role,'program').required)field(role,'program').setCustomValidity('正在识别执行器，请稍候');
  }
  try{
   const config=await transport.serviceOperation('agents-discover',{});if(ticket!==serial)return config;
   root.agentProviderExecutables=config.providers||{};
   for(const role of roles.filter(role=>!requested||role===requested)){
    const input=field(role,'program'),select=field(role,'provider'),before=snapshots[role];
    if(select.value!==before.provider||input.value!==before.program){input.setCustomValidity('');message(role,'');continue;}
    if(defaults&&!input.value&&!input.dataset.userEdited&&!select.dataset.userSelected&&!field(role,'model').value.trim()&&
       (!config.providers?.[select.value]?.available||config.settings?.agents?.[select.value]?.enabled===false)){
     const allowed=[...select.options].map(option=>option.value);
     const available=['codex','claude','grok','gemini','cursor','antigravity','codebuddy','paseo','copilot','kimi','hermes'].find(id=>allowed.includes(id)&&config.providers?.[id]?.available&&config.settings?.agents?.[id]?.enabled!==false);
     if(available){root.providerDiscoveryApplying=true;try{select.value=available;select.dispatchEvent(new Event('change',{bubbles:true}));}finally{root.providerDiscoveryApplying=false;}}
    }
    if(select.value==='mcp'){input.setCustomValidity('');message(role,'');continue;}
    const executable=config.providers?.[select.value]?.executable;
    if(executable&&!(role==='referee'&&input.dataset.userEdited&&!input.value)&&(!input.value||input.value===input.dataset.autoValue&&!input.dataset.userEdited)){input.value=executable;input.dataset.autoValue=executable;delete input.dataset.userEdited;}
    input.setCustomValidity('');
    if(input.value)message(role,'');
    else{
     const text=`未发现 ${select.value}，请在执行器设置中安装，或填写程序路径`;
     if(input.required)input.setCustomValidity(text);message(role,role==='referee'&&!requested?'':text);
    }
   }
   return config;
  }catch(reason){
   if(ticket===serial)for(const role of roles.filter(role=>!requested||role===requested)){
    const input=field(role,'program');if(input.value||field(role,'provider').value==='mcp')continue;
    const text='执行器识别失败：'+(reason.message||String(reason));if(input.required)input.setCustomValidity(text);message(role,text);
   }
  }finally{pending--;button.disabled=pending>0;}
 };
 button.addEventListener('click',()=>void root.discoverRolePrograms());
}
