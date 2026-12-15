import {codexAuthPanel} from "./codex-auth-ui.js";
import {settingsIcon} from "./workspace-ui.js";
import {retentionPanel} from "./retention-ui.js";
import {supervisionPanel} from "./supervision-ui.js";
import {mcpPanel} from "./mcp-ui.js";
import {diagnosticPanel} from "./execution-ui.js";
export function initializeSettings(transport, report) {
  const open=document.querySelector('#agent-settings'),dialog=document.querySelector('#settings-dialog'),form=document.querySelector('#settings-form'),list=document.querySelector('#provider-list'),output=document.querySelector('#provider-result'),error=document.querySelector('#provider-error');
  const field=name=>form.elements.namedItem(name),value=name=>field(name).value;
  const modelChoices=document.createElement('datalist'),modelOptions=document.createElement('select');modelChoices.id='provider-model-choices';field('model').setAttribute('aria-label','模型');field('model').setAttribute('list',modelChoices.id);field('model').after(modelChoices);modelOptions.setAttribute('aria-label','可用模型');modelOptions.hidden=true;field('model').after(modelOptions);modelOptions.addEventListener('change',()=>{if(modelOptions.value){field('model').value=modelOptions.value;field('model').dispatchEvent(new Event('input',{bubbles:true}));}});
  const modelStatus=document.createElement('p');modelStatus.setAttribute('role','status');modelStatus.className='model-catalog-status';modelStatus.hidden=true;field('model').closest('label').after(modelStatus);
  function updateModelStatus(){const entry=catalog?.agent_catalog?.models?.[current?.id];const missing=entry?.authoritative&&value('model').trim()&&!entry.models.some(row=>row.id===value('model').trim());modelStatus.hidden=!missing;modelStatus.textContent=missing?'当前密钥的模型目录不包含此模型，请重新选择并保存。':'';}
  const connectionSummary=document.querySelector('#provider-connection-summary'),connectionOptions=document.createElement('details'),connectionToggle=document.createElement('summary'),connectionFields=document.createElement('fieldset'),connectionLegend=document.createElement('legend');
  connectionOptions.className='provider-connection-options';connectionToggle.textContent='覆盖 CLI 默认配置（可选）';connectionFields.append(connectionLegend);connectionOptions.append(connectionToggle,connectionFields);connectionSummary.after(connectionOptions);
  for(const name of ['provider-type','model','endpoint','api-key','clear-api-key'])connectionFields.append(field(name).closest('label'));
  connectionFields.append(modelStatus);
  let connectionId=null,connectionAuth=null;
  function connectionMode(){
    const id=current?.id,auth=value('auth-mode'),codex=id==='codex',local=codex&&auth==='existing',changed=id!==connectionId||auth!==connectionAuth;
    connectionSummary.hidden=!codex;connectionSummary.textContent=local?'使用上方路径指定的本机 Codex CLI，沿用它的登录、配置和环境；无需在此填写 Key。':'通过本机 Codex CLI 执行，使用此处保存的模型、服务地址和 API Key。';
    connectionLegend.textContent=local?'优先于 CLI 的覆盖项':'API 接口配置';connectionToggle.hidden=!local;
    if(local&&(current?.values.model||current?.values.endpoint))connectionSummary.textContent+=' 下方已保存的覆盖项优先于 CLI 默认配置。';
    if(changed){connectionOptions.open=!local||Boolean(current?.values.model||current?.values.endpoint);connectionId=id;connectionAuth=auth;}
    field('api-key').closest('label').hidden=local;field('clear-api-key').closest('label').hidden=local||!current?.api_key_set;
    if(!codex){connectionLegend.textContent='执行器配置';connectionOptions.open=true;}
    connectionOptions.dataset.connectionMode=local?'local':'api';
  }
  const normal=[['executable','executable',''],['model','model',''],['endpoint','endpoint',''],['auth-mode','auth_mode','existing'],['provider-type','provider_type','kimi']];
  open.querySelector('svg')?.replaceWith(settingsIcon());
  dialog.classList.add('settings-center');
  const layout=document.createElement('div'),navigation=document.createElement('nav'),body=document.createElement('div');layout.className='settings-center-layout';navigation.className='settings-center-nav';navigation.setAttribute('aria-label','应用设置分类');body.className='settings-center-body';
  const sections=[];
  function section(key,title,node){
    const pane=document.createElement('section'),button=document.createElement('button');pane.dataset.settingsPage=key;button.type='button';button.textContent=title;button.setAttribute('aria-pressed','false');
    button.addEventListener('click',()=>{for(const entry of sections){entry.pane.hidden=entry.pane!==pane;entry.button.setAttribute('aria-pressed',String(entry.pane===pane));}if(node.tagName==='DETAILS')node.open=true;});pane.append(node);navigation.append(button);body.append(pane);sections.push({pane,button});return button;
  }
  section('agents','执行器与模型',form);
  const updates=document.createElement('div'),updateState=document.createElement('p'),check=document.createElement('button'),install=document.createElement('button');
  updates.className='update-settings';updateState.setAttribute('role','status');check.type='button';check.textContent='检查更新';install.type='button';install.textContent='下载并安装';install.hidden=true;
  updates.append(updateState,check,install);section('updates','版本更新',updates);
  let available=null;
  async function checkUpdates(automatic=false){
    if(!transport.checkUpdate){updateState.textContent='请在桌面程序中检查更新';return;}
    check.disabled=true;if(!automatic)updateState.textContent='正在检查更新…';
    try{available=await transport.checkUpdate();install.hidden=!available;updateState.textContent=available?`发现新版本 ${available.version}`:'当前已是最新版本';if(available&&automatic){open.setAttribute('aria-label',`发现新版本 ${available.version}，打开应用设置升级`);const badge=document.createElement('span');badge.className='update-badge';badge.textContent='新版本';open.append(badge);}}
    catch(error){if(!automatic)updateState.textContent=`检查更新失败：${error}`;}
    finally{check.disabled=false;}
  }
  check.addEventListener('click',()=>void checkUpdates());
  install.addEventListener('click',async()=>{if(!available)return;install.disabled=true;updateState.textContent='正在下载并校验安装包…';try{updateState.textContent=await transport.installUpdate(available.tag);}catch(error){updateState.textContent=`升级失败：${error}`;}finally{install.disabled=false;}});
  if(transport.checkUpdate)setTimeout(()=>void checkUpdates(true),3000);
  section('mcp','MCP',mcpPanel(transport));
  section('diagnostics','环境诊断',diagnosticPanel(transport));
  section('supervision','全局巡检',supervisionPanel(transport));
  section('retention','日志与清理',retentionPanel(transport));
  const appearance=document.createElement('div');appearance.className='appearance-settings';
  for(const [title,id] of [['主题','theme-toggle'],['布局','layout-toggle'],['语言','language-select'],['历史任务','import-legacy']]){const row=document.createElement('div'),label=document.createElement('span');label.textContent=title;row.append(label,document.getElementById(id));appearance.append(row);}
  section('appearance','界面与导入',appearance);
  const close=document.createElement('button');close.type='button';close.textContent='关闭设置';close.className='settings-center-close';close.addEventListener('click',()=>dialog.close());navigation.prepend(close);layout.append(navigation,body);dialog.append(layout);sections[0].button.click();
  const drafts=new Map();let catalog=null,current=null,loading=false,serial=0,epoch=0,installation=null,installTimer=null,installSerial=0,catalogSerial=0;
  const authPanel=codexAuthPanel(transport,()=>current,()=>{if(!current)return true;return current.key.trim()!==''||current.clear||normal.some(([name,key,fallback])=>current.values[name]!== (current.profile[key]??fallback));},()=>loading);
  form.querySelector('.form-actions').before(authPanel.panel);
  const installationPanel=document.querySelector('#provider-installation');
  const activeInstall=()=>installation&&['queued','running'].includes(installation.status);
  function showInstall(job){installation=job;installationPanel.hidden=!job;if(job){installationPanel.querySelector('[role="status"]').textContent=job.message+' · '+new Date(1000*(job.finished_at??job.started_at)).toLocaleString();installationPanel.querySelector('pre').textContent=job.output||'';installationPanel.querySelector('pre').hidden=!job.output;}controls();}
  async function pollInstall(id,opened,ticket){clearTimeout(installTimer);if(opened!==epoch||ticket!==serial||!dialog.open)return;const reading=++installSerial;
    try{const result=await transport.serviceOperation('agents-installations',{provider:id});if(opened!==epoch||ticket!==serial||reading!==installSerial||!dialog.open)return;const wasActive=activeInstall();showInstall(result.jobs.at(-1)||null);if(wasActive&&installation?.status==='succeeded'){await refreshCatalog();if(opened!==epoch||ticket!==serial||reading!==installSerial||!dialog.open)return;if(current?.id===id)fill(current);}if(activeInstall())installTimer=setTimeout(()=>void pollInstall(id,opened,ticket),1000);}
    catch(reason){if(opened!==epoch||ticket!==serial||reading!==installSerial||!dialog.open)return;installationPanel.hidden=false;installationPanel.querySelector('[role="status"]').textContent='读取安装进度失败：'+(reason.message||String(reason));installTimer=setTimeout(()=>void pollInstall(id,opened,ticket),5000);}
  }
  function message(text,failed=false){error.hidden=!failed;error.textContent=failed?text:'';output.textContent=failed?'':text;}
  function capture(){if(!current)return;for(const [name] of normal)current.values[name]=value(name);current.key=value('api-key');current.clear=field('clear-api-key').checked;}
  function controls(){const ready=Boolean(current)&&!loading;for(const element of form.querySelectorAll('input,select,button'))element.disabled=loading||(!ready&&!['provider','close-settings','reload-provider'].includes(element.name||element.id));field('provider').disabled=loading;document.querySelector('#reload-provider').disabled=loading;for(const button of list.querySelectorAll('button'))button.disabled=loading;
    authPanel.update();updateModelStatus();connectionMode();if(!ready)return;const capabilities=current.capabilities,auth=value('auth-mode');field('endpoint').disabled=!capabilities.endpoint;field('provider-type').disabled=!capabilities.provider_types.length;field('api-key').disabled=auth!=='api_key'||field('clear-api-key').checked;field('clear-api-key').disabled=!current.api_key_set;document.querySelector('#install-provider').disabled=!capabilities.install||Boolean(activeInstall());
  }
  function fill(draft){current=draft;
    const models=catalog?.agent_catalog?.models?.[draft.id]?.models||[];
    modelChoices.replaceChildren(...models.map(row=>{const option=document.createElement('option');option.value=row.id;return option;}));
    const empty=document.createElement('option');empty.value='';empty.textContent='选择可用模型';modelOptions.replaceChildren(empty,...models.map(row=>{const option=document.createElement('option');option.value=row.id;option.textContent=row.label&&row.label!==row.id?`${row.label} · ${row.id}`:row.id;return option;}));modelOptions.value='';modelOptions.hidden=!models.length;
    for(const [name] of normal)field(name).value=draft.values[name];field('api-key').value=draft.key;field('clear-api-key').checked=draft.clear;
    field('executable').placeholder=catalog?.providers?.[draft.id]?.executable||'';
    const auth=field('auth-mode');for(const option of auth.options)option.disabled=!draft.capabilities.auth_modes.includes(option.value);
    const types=field('provider-type');types.closest('label').hidden=!draft.capabilities.provider_types.length;
    field('endpoint').closest('label').hidden=!draft.capabilities.endpoint;
    field('api-key').placeholder=draft.api_key_set?'已保存，留空保留':'';field('clear-api-key').closest('label').hidden=!draft.api_key_set;
    for(const button of list.querySelectorAll('button[data-provider]'))button.setAttribute('aria-pressed',String(button.dataset.provider===draft.id));controls();authPanel.select();
  }
  async function choose(id,reload=false){capture();field('provider').value=id;message('');const ticket=++serial,opened=epoch;current=null;authPanel.select();field('api-key').value='';field('clear-api-key').checked=false;clearTimeout(installTimer);showInstall(null);controls();void pollInstall(id,opened,ticket);
    if(!reload&&drafts.has(id)){fill(drafts.get(id));return;}
    try{const result=await transport.serviceOperation('agents-profile',{provider:id});if(ticket!==serial||opened!==epoch||!dialog.open)return;
      const values=Object.fromEntries(normal.map(([name,key,fallback])=>[name,result.profile[key]??fallback]));
      const draft={...result,values,key:'',clear:false};drafts.set(id,draft);fill(draft);
    }catch(reason){if(ticket===serial&&opened===epoch){message(reason.message||String(reason),true);controls();}}
  }
  async function refreshCatalog(){const reading=++catalogSerial,opened=epoch;const result=await transport.serviceOperation('config');if(reading!==catalogSerial||opened!==epoch||!dialog.open)return;catalog=result;const selected=value('provider');const ids=Object.keys(catalog.providers);field('provider').replaceChildren(...ids.map(id=>{const option=document.createElement('option');option.value=option.textContent=id;return option;}));field('provider').value=ids.includes(selected)?selected:ids.includes('codex')?'codex':ids[0];list.replaceChildren();
    for(const [id,provider] of Object.entries(catalog.providers)){const row=document.createElement('tr'),name=document.createElement('td'),button=document.createElement('button');button.type='button';button.dataset.provider=id;button.setAttribute('aria-label',`配置 ${id}`);button.textContent=id;button.addEventListener('click',()=>{if(!loading)void choose(id);});name.append(button);row.append(name);for(const text of [provider.available?'已发现':'未安装',catalog.settings.agents[id]?.api_key_set?'已保存凭据':'']){const cell=document.createElement('td');cell.textContent=text;row.append(cell);}list.append(row);}
  }
  open.addEventListener('click',async()=>{if(dialog.open)return;sections[available?1:0].button.click();epoch++;dialog.showModal();message('');loading=true;controls();const opened=epoch;try{await refreshCatalog();if(opened!==epoch||!dialog.open)return;loading=false;await choose(value('provider'));}catch(reason){if(opened===epoch){loading=false;message(reason.message||String(reason),true);controls();}}});
  field('provider').addEventListener('change',()=>{if(!loading)void choose(value('provider'));});
  document.querySelector('#reload-provider').addEventListener('click',async()=>{if(loading)return;const opened=epoch;loading=true;controls();try{await refreshCatalog();if(opened!==epoch||!dialog.open)return;loading=false;await choose(value('provider'),true);}catch(reason){if(opened===epoch)message(reason.message||String(reason),true);}finally{if(opened===epoch){loading=false;controls();}}});
  document.querySelector('#close-settings').addEventListener('click',()=>dialog.close());dialog.addEventListener('close',()=>{epoch++;serial++;clearTimeout(installTimer);for(const input of dialog.querySelectorAll('.mcp-settings input[type="password"]'))input.value='';authPanel.close();drafts.clear();current=null;loading=false;field('api-key').value='';field('clear-api-key').checked=false;});
  form.addEventListener('input',()=>{capture();controls();});form.addEventListener('change',()=>{capture();controls();});
  async function action(name){if(loading||!current)return;capture();const draft=current,id=draft.id,opened=epoch;let payload={provider:id};if(name==='agents-save'){
      const profile={id,revision:draft.revision};for(const [fieldName,key,fallback] of normal){if(key==='provider_type'&&!draft.capabilities.provider_types.length)continue;if(key==='endpoint'&&!draft.capabilities.endpoint)continue;const prior=draft.profile[key]??fallback;if(draft.values[fieldName]!==prior)profile[key]=draft.values[fieldName];}
      if(draft.key.trim()&&!draft.clear)profile.api_key=draft.key;if(draft.clear)profile.clear_api_key=true;payload={complete:true,agents:[profile]};
    }
    loading=true;controls();message('');let saved=false;
    try{const result=await transport.serviceOperation(name,payload);if(opened!==epoch||!dialog.open)return;
      if(name==='agents-install'){showInstall(result);void pollInstall(id,opened,serial);}
      else if(name==='agents-save'){saved=true;draft.key='';draft.clear=false;field('api-key').value='';field('clear-api-key').checked=false;drafts.delete(id);if(id==='codex'&&['api_key','clear_api_key','endpoint','auth_mode'].some(key=>key in payload.agents[0]))await refreshCatalog();if(opened!==epoch||!dialog.open)return;loading=false;await choose(id,true);if(current?.id===id){message('配置已保存');document.dispatchEvent(new CustomEvent('agent-settings-saved',{detail:{provider:id}}));}else if(value('provider')===id)message(error.hidden?'配置已保存，请重新读取':'配置已保存，重新读取失败：'+error.textContent,true);}
      else{message(result.stdout||result.stderr||(result.success===false?'执行失败':'检测完成'),result.success===false);await refreshCatalog();if(opened!==epoch||!dialog.open)return;fill(draft);}
    }catch(reason){if(opened===epoch)message((saved?'配置已保存，刷新失败：':'')+(reason.message||String(reason)),true);}
    finally{if(opened===epoch){loading=false;controls();}}
  }
  form.addEventListener('submit',event=>{event.preventDefault();void action('agents-save');});document.querySelector('#probe-provider').addEventListener('click',()=>void action('agents-probe'));document.querySelector('#install-provider').addEventListener('click',()=>void action('agents-install'));controls();
}
