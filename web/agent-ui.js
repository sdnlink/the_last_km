// AM-CONTRACT FORM1: 加载需求详情时更新冻结视图；角色切换按钮选择应用接口或CLI，保留手输模型并按连接目录验证，保存和重载不丢选择。 验收：UI1、UI2
// AM-CONTRACT RUI-01: 需求总览复用现有面板及编辑器，详情和刷新保留清晰的导航与焦点。
// AM-CONTRACT SHARED_REQUIREMENT: 需求页补充按钮及待补充操作先向composer派发focus-requirement事件，再聚焦原textarea；共享布局监听切用途，原布局无监听仍正常。 输入为所属任务现有DOM，输出为单一可见输入；用途切换不提交或清理，错误保留原表单与草稿。
import {installRoleDiscovery} from "./role-discovery.js";
// Shared task inputs and operations for HTTP and Tauri.
import {historyPanel, ordinaryProjectHistory, assignmentRecords} from "./history-ui.js";
import {executionFields,configureExecutionFields,executionInput,executionCreation,diagnosticPanel} from "./execution-ui.js";
import {browserPanel} from "./browser-ui.js";
import { acceptanceEditor, acceptanceView, designDelivery, planApproval, frozenRequirementsView } from "./acceptance-ui.js";
import {resourceFields,configureResourceFields,resourceInput,resourceCreation,resourcePanel} from "./resource-ui.js";
import { projectChecks } from "./project-checks-ui.js";
import { workflowStepId } from "./workspace-ui.js";
export function automaticRecoveryPending(task) {
  return task.kind === "agent" && ["Failed", "Interrupted"].includes(task.status)
    && ["waiting", "starting"].includes(task.workflow?.recovery_wait?.status);
}
export function parseRepositories(text){
  const result={},names=new Set(["main"]);
  for(const line of text.split("\n").map((line)=>line.trim()).filter(Boolean)){
    const separator=line.indexOf("=");const name=line.slice(0,separator).trim(),path=line.slice(separator+1).trim();
    if(separator<1||!name||!path||names.has(name.toLowerCase())||!/^[a-zA-Z0-9_-]{1,64}$/.test(name)||Object.hasOwn(result,name))throw new Error("附加仓库须填写唯一的名称=绝对路径，main 为主仓库");
    names.add(name.toLowerCase());
    Object.defineProperty(result,name,{value:path,enumerable:true});
  }return result;
}
let modelListSequence=0;
export function roleFields(root, disabled=false) {
  for (const [role,title] of [["worker","Worker"],["reviewer","Reviewer"],["referee","Referee"]]) {
    const group=document.createElement("fieldset");group.dataset.role=role;const legend=document.createElement("legend");legend.textContent=title;group.append(legend);
    const connection=document.createElement('input'),connectionBox=document.createElement('div'),connectionStatus=document.createElement('span'),connectionToggle=document.createElement('button');connection.type='hidden';connection.name=`${role}-connection`;connection.defaultValue='settings';connectionBox.className='role-connection';connectionStatus.dataset.roleConnection=role;connectionStatus.setAttribute('role','status');connectionToggle.type='button';connectionToggle.dataset.roleConnectionToggle=role;connectionToggle.hidden=true;connectionToggle.disabled=disabled;connectionBox.append(connection,connectionStatus,connectionToggle);group.append(connectionBox);
    connectionToggle.addEventListener('click',()=>{connection.value=connection.value==='cli'?'settings':'cli';applyModelCatalog(root,root.agentModelCatalog);});
    for(const [name,title] of [["program","执行器绝对路径"],["model","模型"]]){
      const label=document.createElement("label");label.textContent=title;const input=document.createElement("input");input.name=`${role}-${name}`;input.disabled=disabled;input.required=false;
      if(name==="model"){
        const list=document.createElement("datalist");list.id=`model-options-${++modelListSequence}`;list.dataset.role=role;input.setAttribute("list",list.id);group.append(list);
      }
      label.append(input);group.append(label);
      if(name==='model'){
        const choices=document.createElement('select');choices.setAttribute('aria-label',`${title} · ${role} 可用模型`);choices.dataset.roleModel=role;choices.disabled=disabled;choices.hidden=true;
        choices.addEventListener('change',()=>{if(choices.value){input.value=choices.value;input.dispatchEvent(new Event('input',{bubbles:true}));}});label.append(choices);const modelStatus=document.createElement('span');modelStatus.dataset.roleModelStatus=role;modelStatus.setAttribute('role','status');modelStatus.hidden=true;label.append(modelStatus);
      }
    }
    const backendLabel=document.createElement("label");backendLabel.textContent="Paseo 后端";backendLabel.hidden=true;
    const backend=document.createElement("input");backend.name=`${role}-backend`;backend.defaultValue="claude";backend.disabled=disabled;
    const backendList=document.createElement("datalist");backendList.id=`backend-options-${++modelListSequence}`;backendList.dataset.backendRole=role;backend.setAttribute("list",backendList.id);backendLabel.append(backend,backendList);group.append(backendLabel);
    for(const [name,title,values] of [["provider","执行器类型",["codex","claude","grok","gemini","cursor","antigravity","codebuddy","glm","deepseek","paseo","mcp",...(role==="worker"?["copilot","kimi","hermes"]:[])]],["effort","推理强度",["","low","medium","high","xhigh","max"]]]){
      const label=document.createElement("label");label.textContent=title;const select=document.createElement("select");select.name=`${role}-${name}`;select.disabled=disabled;
      for(const value of values){const option=document.createElement("option");option.value=value;option.textContent=value||"默认";select.append(option);}label.append(select);group.append(label);
      if(name==='effort'){const status=document.createElement('span');status.dataset.roleEffort=role;status.setAttribute('role','status');label.append(status);}
      if(name==="provider")select.addEventListener("change",()=>{
        const program=root.querySelector(`[name="${role}-program"]`);
        const executables=root.agentProviderExecutables||{};
        if(program&&(!program.value||program.value===executables[select.dataset.previousProvider]?.executable)){
          program.value=executables[select.value]?.executable||"";
          if(program.value)program.dataset.autoValue=program.value;
          delete program.dataset.userEdited;
        }
        program?.setCustomValidity('');
        if(!root.providerDiscoveryApplying)select.dataset.userSelected='true';
        select.dataset.previousProvider=select.value;
        if(select.value!=='mcp'&&!program?.value)void root.discoverRolePrograms?.({role});
        backendLabel.hidden=select.value!=="paseo";
      });
    }
    for(const [name,title,type] of [["server","MCP 服务编号","input"],["tool","模型工具名","input"],["arguments","模型工具参数模板（JSON）","textarea"]]){
      const label=document.createElement("label");label.textContent=title;label.dataset.mcpRole=role;label.hidden=true;
      const input=document.createElement(type);input.name=`${role}-mcp-${name}`;input.disabled=disabled;
      if(name==="arguments")input.defaultValue=JSON.stringify({prompt:"{prompt}"});
      if(name==="server"){const list=document.createElement("datalist");list.id=`mcp-servers-${++modelListSequence}`;list.dataset.mcpServers=role;input.setAttribute("list",list.id);group.append(list);}
      label.append(input);group.append(label);
    }
    group.querySelector(`[name="${role}-provider"]`).addEventListener("change",()=>syncMcpRole(root,role));
    root.append(group);
  }
  if(root.dataset.roleConfiguration==='true'){
    for(const role of ['worker','reviewer','referee']){
      const group=root.querySelector(`fieldset[data-role="${role}"]`),legend=group.querySelector('legend');
      let after=legend;for(const field of ['model','provider','effort']){const label=group.querySelector(`[name="${role}-${field}"]`).closest('label');after.after(label);after=label;}
    }
    return;
  }
  const options=document.createElement('details');options.className='role-options';options.open=root.id!=='role-fields';
  const summary=document.createElement('summary');summary.textContent='高级角色配置';const grid=document.createElement('div');grid.className='role-advanced-grid';options.append(summary,grid);
  for(const role of ['worker','reviewer','referee']){
    const group=root.querySelector(`fieldset[data-role="${role}"]`);
    if(role==='referee'){grid.append(group);continue;}
    const technical=document.createElement('fieldset'),legend=document.createElement('legend');legend.textContent=role==='worker'?'Worker':'Reviewer';technical.append(legend);
    for(const name of ['program','backend','effort','mcp-arguments'])technical.append(group.querySelector(`[name="${role}-${name}"]`).closest('label'));
    const provider=group.querySelector(`[name="${role}-provider"]`).closest('label');group.prepend(provider);grid.append(technical);
  }
  root.append(options);
}
function syncMcpRole(root,role){
  const mcp=root.querySelector(`[name="${role}-provider"]`).value==="mcp";
  const program=root.querySelector(`[name="${role}-program"]`);program.required=false;program.closest('label').hidden=mcp;
  for(const label of root.querySelectorAll(`[data-mcp-role="${role}"]`)){label.hidden=!mcp;label.querySelector('input,textarea').required=mcp&&role!=="referee"&&!label.querySelector('[name$="-arguments"]');}
  const discovery=root.querySelector('.role-discovery-actions');if(discovery)discovery.hidden=['worker','reviewer','referee'].every(name=>root.querySelector(`[name="${name}-provider"]`)?.value==='mcp');
}
async function mcpServers(root,transport){
  const saved=await transport.serviceOperation("mcp-settings",{}).catch(()=>({servers:[]}));
  for(const list of root.querySelectorAll('datalist[data-mcp-servers]'))list.replaceChildren(...saved.servers.map(row=>{const option=document.createElement('option');option.value=row.id;return option;}));
}
function readRole(root,role,prior={}){
  const value=name=>root.querySelector(`[name="${role}-${name}"]`).value;
  const modelError=root.querySelector(`[name="${role}-model"]`).dataset.modelError;if(modelError)throw new Error(`${role}：${modelError}`);
  const effortError=root.querySelector(`[name="${role}-effort"]`).dataset.modelError;if(effortError)throw new Error(`${role}：${effortError}`);
  const provider=value('provider');if(role==='referee'&&!(provider==='mcp'?value('mcp-server'):value('program')))return null;
  if(provider!=='mcp'&&!value('program').trim())throw new Error(`未识别到 ${role} 的 ${provider} 执行器，请在执行器设置中安装，或在高级角色配置中填写路径`);
  const output={...prior,program:provider==='mcp'?'':value('program'),provider,backend:value('backend'),model:value('model'),reasoning_effort:value('effort'),connection_mode:provider==='mcp'?'settings':value('connection')};
  if(provider==='mcp'){const args=JSON.parse(value('mcp-arguments'));if(!args||Array.isArray(args)||typeof args!=='object')throw new Error('模型工具参数模板须为 JSON 对象');output.mcp={server:value('mcp-server').trim(),tool:value('mcp-tool').trim(),arguments:args};}
  else delete output.mcp;return output;
}
export function applyModelCatalog(root, catalog) {
  root.agentModelCatalog=catalog;
  root.applyRoleModelCatalog=next=>applyModelCatalog(root,next);
  for(const list of root.querySelectorAll("datalist[data-role]")){
    const role=list.dataset.role;
    const provider=root.querySelector(`[name="${role}-provider"]`)?.value;
    const backend=root.querySelector(`[name="${role}-backend"]`)?.value;
    const connection=root.querySelector(`[name="${role}-connection"]`);if(connection&&['glm','deepseek','mcp'].includes(provider))connection.value='settings';const cli=connection?.value==='cli',api=catalog?.connections?.[provider]?.api_configured;
    const connectionStatus=root.querySelector(`[data-role-connection="${role}"]`),connectionToggle=root.querySelector(`[data-role-connection-toggle="${role}"]`);
    if(connectionStatus){connectionStatus.textContent=provider==='mcp'?'通过 MCP 接入':api&&!cli?'已配置 API 接入（通过 CLI 执行）':'使用本机 CLI 登录与配置';connectionToggle.hidden=!api||catalog?.connections?.[provider]?.cli_supported===false;connectionToggle.textContent=cli?'改用应用 API':'改用 CLI';}
    const providerModels=cli&&api?catalog?.cli_models?.[provider]:catalog?.models?.[provider],defaultModel=cli?'':catalog?.default_models?.[provider];
    const models=provider==="paseo"
      ?catalog?.paseo_backends?.find((item)=>item.id===backend)?.models||catalog?.models?.[backend]?.models||[]
      :providerModels?.models||[];
    list.replaceChildren(...models.map((model)=>{
      const option=document.createElement("option");option.value=model.id;option.label=model.label||model.id;return option;
    }));
    const input=root.querySelector(`[name="${role}-model"]`),choices=root.querySelector(`[data-role-model="${role}"]`),effort=root.querySelector(`[name="${role}-effort"]`),notice=root.querySelector(`[data-role-effort="${role}"]`);
    if(choices){const placeholder=document.createElement('option');placeholder.value='';placeholder.textContent='选择可用模型';choices.replaceChildren(placeholder,...models.map(row=>{const option=document.createElement('option');option.value=row.id;option.textContent=row.label&&row.label!==row.id?`${row.label} · ${row.id}`:row.id;return option;}));choices.value=models.some(row=>row.id===input.value)?input.value:'';choices.hidden=!models.length;}
    input.placeholder=defaultModel?`沿用执行器配置：${defaultModel}`:"沿用执行器配置";
    const model=models.find(row=>row.id===(input.value||defaultModel)),supported=model?.supported_reasoning_efforts,selected=effort.value;
    const modelNotice=root.querySelector(`[data-role-model-status="${role}"]`),effective=input.value||defaultModel,unavailable=providerModels?.authoritative&&effective&&!model;
    input.dataset.modelError=unavailable?'当前密钥的目录不包含此模型，请刷新并重新选择':'';input.setCustomValidity(input.dataset.modelError);if(modelNotice){modelNotice.hidden=!unavailable;modelNotice.textContent=input.dataset.modelError;}

    const known=Array.isArray(supported),values=known?supported:['low','medium','high','xhigh','max'];
    const defaults=document.createElement('option');defaults.value='';defaults.textContent='沿用执行器配置';
    effort.replaceChildren(defaults,...values.map(value=>{const option=document.createElement('option');option.value=value;option.textContent=known?value:`${value}（未验证）`;return option;}));
    if(selected&&!values.includes(selected)){const option=document.createElement('option');option.value=selected;option.textContent=`${selected}（当前模型未声明支持）`;effort.append(option);}
    effort.value=selected;effort.dataset.modelError=known&&selected&&!supported.includes(selected)?'当前模型未声明支持此推理强度，请重新选择或沿用执行器配置':'';effort.setCustomValidity(effort.dataset.modelError);
    notice.textContent=known?(selected&&!supported.includes(selected)?'请调整当前模型不支持的推理强度':'推理强度来自当前模型目录'):'模型目录未提供推理强度能力；显式档位尚未验证';
    if(!input.dataset.effortBound){input.dataset.effortBound='true';input.addEventListener('input',()=>applyModelCatalog(root,root.agentModelCatalog));effort.addEventListener('change',()=>applyModelCatalog(root,root.agentModelCatalog));}

  }
  for(const list of root.querySelectorAll("datalist[data-backend-role]")){
    const role=list.dataset.backendRole;
    list.replaceChildren(...(catalog?.paseo_backends||[]).map((backend)=>{
      const option=document.createElement("option");option.value=backend.id;option.label=backend.label||backend.id;return option;
    }));
    const field=root.querySelector(`[name="${role}-backend"]`);
    const provider=root.querySelector(`[name="${role}-provider"]`);
    if(field?.parentElement)field.parentElement.hidden=provider?.value!=="paseo";
    if(field&&!field.dataset.catalogBound){field.dataset.catalogBound="true";field.addEventListener("input",()=>applyModelCatalog(root,root.agentModelCatalog));}
  }
  for(const select of root.querySelectorAll('select[name$="-provider"]')){
    if(select.dataset.catalogBound)continue;
    select.dataset.catalogBound="true";
    select.addEventListener("change",()=>applyModelCatalog(root,root.agentModelCatalog));
  }
}
const maxAttachmentBytes = 10 * 1024 * 1024;
const imageExtensions = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/webp': 'webp' };
const previewTypes = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', webp: 'image/webp' };

function readAttachment(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

export async function uploadFiles(files, transport) {
  if (files.length > 20) throw new Error("最多添加 20 个附件");
  const result = [];
  for (const file of files) {
    if (!file.size || file.size > maxAttachmentBytes) throw new Error(`${file.name} 须为 1 字节到 10 MiB`);
    const data = (await readAttachment(file)).split(",")[1];
    const attachment = await transport.serviceOperation("attachments-upload", { name: file.name, base64: data });
    result.push(attachment.id);
  }
  return result;
}
export function setupAgentCreation(form, fields, addModule, transport) {
  const projectPath=form.elements.namedItem('project-cwd'),chooseDirectory=document.createElement('button');projectPath.setAttribute('aria-label','项目绝对路径');chooseDirectory.type='button';chooseDirectory.className='choose-project-directory';chooseDirectory.textContent='选择目录';projectPath.closest('label').after(chooseDirectory);
  const picker=document.createElement('dialog');picker.className='directory-picker';picker.setAttribute('aria-label','选择项目目录');
  const heading=document.createElement('h2'),location=document.createElement('input'),open=document.createElement('button'),up=document.createElement('button'),list=document.createElement('div'),select=document.createElement('button'),cancel=document.createElement('button'),error=document.createElement('p');
  heading.textContent='选择项目目录';location.setAttribute('aria-label','目录路径');open.textContent='打开';up.textContent='上一级';select.textContent='使用此目录';cancel.textContent='取消';error.setAttribute('role','alert');error.hidden=true;list.className='directory-list';
  const navigation=document.createElement('div'),actions=document.createElement('div');navigation.className='directory-navigation';actions.className='directory-actions';navigation.append(location,open,up);actions.append(cancel,select);picker.append(heading,navigation,error,list,actions);document.body.append(picker);
  let current='',parent=null,directoryRequest=0,currentGit=null,selectedGit=null;
  const searchBox=document.createElement('input');
  searchBox.type='search';
  searchBox.placeholder='搜索当前目录下的路径';
  searchBox.setAttribute('aria-label',searchBox.placeholder);
  const refreshIndex=document.createElement('button');
  refreshIndex.type='button';
  refreshIndex.textContent='刷新索引';
  refreshIndex.hidden=true;
  const searchControls=document.createElement('div'),searchStatus=document.createElement('p');
  searchControls.className='directory-navigation directory-search';
  searchControls.append(searchBox,refreshIndex);
  searchStatus.setAttribute('role','status');
  searchStatus.hidden=true;
  navigation.after(searchControls,searchStatus);
  let timer, rows=[], resultKey;
  function render(entries,matching=false) {
    const key=JSON.stringify([entries,matching]);
    if(key===resultKey)return;
    resultKey=key;
    const focused=document.activeElement?.dataset.directoryPath;
    list.replaceChildren(...entries.map(row=>{
      const button=document.createElement('button');
      button.type='button';
      button.textContent=matching?row.path:row.name;
      button.dataset.userContent='';
      button.dataset.directoryPath=row.path;
      button.addEventListener('click',()=>load(row.path));
      return button;
    }));
    if(focused)Array.from(list.children).find(button=>button.dataset.directoryPath===focused)?.focus();
  }
  function showError(reason){error.textContent=reason.message||String(reason);error.hidden=false;}
  async function load(path){
    clearTimeout(timer);
    const request=++directoryRequest;
    searchBox.value='';
    refreshIndex.hidden=searchStatus.hidden=error.hidden=true;
    searchBox.disabled=select.disabled=true;
    render([]);
    try{
      const result=await transport.serviceOperation('project-directories',{path});
      if(request!==directoryRequest)return;
      current=result.path;parent=result.parent;currentGit=result.git;rows=result.directories;
      location.value=current;up.disabled=!parent;
      render(rows);
      searchBox.disabled=select.disabled=false;
    }catch(reason){if(request===directoryRequest)showError(reason);}
  }
  function searchPaths(refresh=false){
    clearTimeout(timer);
    const request=++directoryRequest,query=searchBox.value.trim();
    error.hidden=true;
    refreshIndex.hidden=searchStatus.hidden=!query;
    if(!query){render(rows);return;}
    render([],true);
    searchStatus.textContent='正在搜索目录';
    async function find(reset){
      try{
        const result=await transport.serviceOperation('project-directory-search',{path:current,query,refresh:reset});
        if(request!==directoryRequest||!picker.open)return;
        render(result.directories,true);
        const label=result.directories.length?'显示 '+result.directories.length+' 个匹配目录':'没有匹配目录';
        searchStatus.textContent=result.indexing?'正在索引 · '+label:result.limited?label+' · 已达索引上限':label;
        if(result.indexing)timer=setTimeout(()=>find(false),150);
      }catch(reason){if(request===directoryRequest){searchStatus.hidden=true;showError(reason);}}
    }
    timer=setTimeout(()=>find(refresh),refresh?0:180);
  }
  searchBox.addEventListener('input',()=>searchPaths());
  refreshIndex.addEventListener('click',()=>searchPaths(true));
  picker.addEventListener('close',()=>{clearTimeout(timer);directoryRequest++;});
  form.addEventListener('reset',()=>{selectedGit=null;});
  chooseDirectory.addEventListener('click',()=>{picker.showModal();void load(projectPath.value);});open.addEventListener('click',()=>load(location.value));location.addEventListener('keydown',event=>{if(event.key==='Enter'&&!event.isComposing){event.preventDefault();void load(location.value);}});up.addEventListener('click',()=>load(parent));cancel.addEventListener('click',()=>picker.close());select.addEventListener('click',()=>{projectPath.value=current;selectedGit=currentGit;projectPath.dispatchEvent(new Event('input',{bubbles:true}));update();picker.close();});
  resourceCreation(form.querySelector("#resource-fields"));
  executionCreation(form.querySelector("#execution-fields"));
  const roleRoot=form.querySelector("#role-fields");installRoleDiscovery(roleRoot,transport);
  const discovery=projectChecks(form,transport);
  const acceptance=acceptanceEditor(form.querySelector("#acceptance-fields"),discovery);
  const mode = form.elements.namedItem("task-kind");
  const agent = form.querySelector("#agent-fields");
  const deliveryType=form.elements.namedItem('delivery-type');
  const developmentKind=form.elements.namedItem('development-kind');
  const requirement=form.elements.namedItem('requirement');
  let specifiedKind=false;
  function suggestDevelopmentKind(){
    if(specifiedKind)return;
    const text=requirement.value;
    developmentKind.value=/(?:不改变|保持|维持|不影响).{0,8}(?:原有|现有|对外|外部)?行为|行为(?:不变|一致)|\brefactor\b/i.test(text)
      ?'refactor'
      :/\b(?:bug(?:fix)?|regression|regressed)\b|复现|修复|期望.{0,25}(?:实际|却)|实际.{0,25}(?:期望|预期)|报错|崩溃|故障/i.test(text)
        ?'bugfix':'feature';
  }
  requirement.addEventListener('input',suggestDevelopmentKind);
  developmentKind.addEventListener('change',()=>specifiedKind=true);
  function update() {
    const enabled = mode.value === "agent";
    const design = enabled && deliveryType.value === "design";
    form.elements.namedItem('name').required=!enabled;
    agent.hidden = !enabled;
    for (const input of agent.querySelectorAll("input,textarea,select,button")) input.disabled = !enabled;
    developmentKind.disabled=!enabled||deliveryType.value!=='code';
    developmentKind.closest('label').hidden=developmentKind.disabled;
    acceptance.setManualApproval(deliveryType.value!=='code');
    fields.hidden = enabled;
    for (const input of fields.querySelectorAll("input,textarea,button")) input.disabled = enabled;
    addModule.hidden = enabled;
    for(const role of ["worker","reviewer","referee"])syncMcpRole(form,role);
    discovery.update();
    form.querySelector("#design-brief").disabled = !design;
    form.querySelector("#design-brief").hidden = !design;
    form.querySelector("#create-repositories").hidden = design;
    form.querySelector("#create-check-options").hidden = design;
    form.querySelector("#create-publication-policy").hidden = selectedGit === false;
    form.querySelector("#create-title").textContent = design ? "新建界面设计任务" : enabled ? "新建开发任务" : "新建命令任务";
  }
  mode.addEventListener("change", update);
  deliveryType.addEventListener('change',update);
  return {
    async reset() {
      specifiedKind=false;
      suggestDevelopmentKind();
      acceptance.reset();
      discovery.reset();
      roleRoot.resetRoleDiscovery();roleRoot.querySelector('.role-options').open=false;form.querySelector('#create-runtime-options').open=false;form.querySelector('#create-check-options').open=false;update();
      const detection=roleRoot.discoverRolePrograms({defaults:true});
      const config = await transport.serviceOperation?.("config").catch(() => null);
      await detection;
      await mcpServers(roleRoot,transport);
      for(const select of roleRoot.querySelectorAll('select[name$="-provider"]'))select.dataset.previousProvider=select.value;
      if(config?.agent_catalog)applyModelCatalog(form.querySelector("#role-fields"),config.agent_catalog);
    },
    async input() {
      if (mode.value !== "agent") return null;
      await roleRoot.discoverRolePrograms();
      const plan = discovery.selection();
      const value = (name) => form.elements.namedItem(name).value;
      const role = (name) => readRole(form,name);
      if (deliveryType.value === "design") {
        const design_brief = Object.fromEntries(["audience", "scenarios", "devices", "brand"].map(key => [key, value(`design-${key}`)]));
        return {task_type:"design",design_brief,requirement:value("requirement"),cwd:value("project-cwd"),
          worker:role("worker"),reviewer:role("reviewer"),referee:role("referee"),
          max_agent_calls:Number(value("max-calls")),max_runtime_seconds:Number(value("max-minutes"))*60,
          max_tokens:Number(value("max-tokens")),max_cost_usd:Number(value("max-cost-usd")),
          max_storage_mb:Number(value("max-storage-mb")),...resourceInput(form),...executionInput(form)};
      }
      return { requirement: value("requirement"), task_type: value("delivery-type"), ...(!developmentKind.disabled?{development_kind:developmentKind.value}:{}), cwd: value("project-cwd"), repositories:parseRepositories(value("repositories")), worker: role("worker"), reviewer: role("reviewer"),
        referee: role("referee"),
        max_agent_calls: Number(value("max-calls")), max_runtime_seconds: Number(value("max-minutes")) * 60,
        max_tokens:Number(value("max-tokens")),max_cost_usd:Number(value("max-cost-usd")),...resourceInput(form),...executionInput(form),
        max_storage_mb: Number(value("max-storage-mb")), checks:Object.fromEntries(discovery.commands().map((command,index)=>[`check:${index+1}`,command])),
        auto_merge: true, acceptance_plan:plan, ...acceptance.input() };
    },
  };
}

export function agentPanel(task, transport, refresh, report) {
  const acceptance=acceptanceView();
  const approvals=planApproval(task.id,transport,refresh);
  const panel = document.createElement("section");
  panel.className = "agent-progress";
  panel.dataset.agentTaskId = task.id;
  const progress = document.createElement("p");
  progress.setAttribute("role", "status");
  const deliveries = historyPanel(task,transport);
  const drawings = task.workflow?.task_type === "design" ? designDelivery(task.id,transport) : null;
  const versions = task.workflow?.directory_project ? ordinaryProjectHistory(task.workflow.directory_project,transport) : null;
  const metrics=document.createElement("div");metrics.className="agent-metrics";
  const metricValues=[];
  for(const label of ["已验收交付","模型调用","运行时长","后续需求"]){const card=document.createElement("dl"),title=document.createElement("dt"),value=document.createElement("dd");card.className="metric";title.textContent=label;card.append(title,value);metricValues.push(value);metrics.append(card);}
  const operations = document.createElement("section");
  operations.dataset.settingsSection="requirements";operations.className="requirement-operations";
  const pending=document.createElement("ol");pending.className="pending-inputs";pending.setAttribute("aria-label","待处理追加需求");const pendingTitle=document.createElement("h3");pendingTitle.textContent="待应用补充";operations.append(pendingTitle,pending);
  const analyses=document.createElement('ol');analyses.className='input-reviews';analyses.setAttribute('aria-label','Reviewer 需求分析');
  const analysisHistory=document.createElement('section'),analysisEmpty=document.createElement('p');analysisHistory.className='requirement-analysis';analysisEmpty.textContent='暂无需求分析记录';analysisHistory.append(analyses,analysisEmpty);
  const requirements=document.createElement('section');requirements.className='requirement-overview';requirements.setAttribute('aria-label','需求总览');
  const requirementHeader=document.createElement('header'),requirementTitle=document.createElement('h2'),requirementRefresh=document.createElement('button'),requirementText=document.createElement('div'),requirementError=document.createElement('p'),attachments=document.createElement('ul');
  requirementTitle.textContent='需求总览';requirementRefresh.type='button';requirementRefresh.textContent='刷新需求';requirementText.className='requirement-text';requirementText.dataset.userContent='';requirementText.setAttribute('aria-label','当前完整需求');requirementError.setAttribute('role','alert');requirementError.hidden=true;attachments.setAttribute('aria-label','需求附件');attachments.dataset.userContent='';
  requirementHeader.append(requirementTitle,requirementRefresh);
  const requirementPreview=document.createElement('p');requirementPreview.className='requirement-preview';requirementPreview.dataset.userContent='';requirementPreview.textContent=task.name;requirementPreview.setAttribute('aria-label','需求摘要');
  const requirementLayout=document.createElement('div'),requirementCard=document.createElement('section'),currentHeading=document.createElement('h3');
  requirementLayout.className='requirement-layout';requirementCard.className='requirement-card';currentHeading.textContent='当前需求';
  const requirementStats=document.createElement('dl'),requirementCounts=[],requirementState=document.createElement('p'),requirementActions=document.createElement('div'),editRequirement=document.createElement('button'),readRequirement=document.createElement('button');
  requirementStats.className='requirement-stats';requirementStats.setAttribute('aria-label','需求处理数量');requirementState.className='requirement-state';requirementState.setAttribute('role','status');requirementActions.className='requirement-actions';
  for(const text of ['待处理补充','后续排队','分析记录']){const group=document.createElement('div'),label=document.createElement('dt'),value=document.createElement('dd');label.textContent=text;value.textContent='0';group.append(label,value);requirementStats.append(group);requirementCounts.push(value);}
  editRequirement.type=readRequirement.type='button';editRequirement.textContent='补充需求';readRequirement.textContent='查看完整需求';requirementActions.append(editRequirement,readRequirement);
  const requirementSource=document.createElement('section'),sourceHeading=document.createElement('h3'),frozenRequirements=frozenRequirementsView(),businessRequirements=document.createElement('section'),businessEmpty=document.createElement('p'),readSources=document.createElement('button');requirementSource.className='requirement-source';sourceHeading.textContent='当前完整需求';requirementSource.append(sourceHeading,requirementText,attachments);businessEmpty.textContent='尚未冻结业务需求';readSources.type='button';readSources.textContent='查看需求来源';readSources.addEventListener('click',()=>openRequirement('source'));businessRequirements.append(frozenRequirements,businessEmpty,readSources);
  requirementCard.append(currentHeading,requirementState,requirementPreview,requirementActions);
  requirementLayout.append(requirementCard);
  requirements.append(requirementHeader,requirementLayout);
  readRequirement.addEventListener('click',()=>openRequirement('source'));
  let requirementKey='',loadedRequirementKey=null,requirementsBusy=false,requirementRevision=0,attachmentPaths='';
  requirements.load=async(force=false)=>{
    if(requirementsBusy||(!force&&loadedRequirementKey===requirementKey))return;
    requirementsBusy=true;const key=requirementKey;requirementRefresh.disabled=true;requirementError.hidden=true;
    try {
      const detail = await transport.taskOperation(task.id, 'detail');
      const {requirement, attachments: paths = []} = detail.workflow.config;
      if (requirementText.textContent !== requirement) requirementText.textContent = requirement;
      const preview = requirement.split(/\n\s*\n/)[0] || task.name;
      if (requirementPreview.textContent !== preview) requirementPreview.textContent = preview;
      const pathsKey = JSON.stringify(paths);
      if (attachmentPaths !== pathsKey) {
        attachmentPaths = pathsKey;
        attachments.replaceChildren(...paths.map(path => {
          const item = document.createElement('li');
          item.textContent = path;
          return item;
        }));
        attachments.hidden = !paths.length;
      }
      frozenRequirements.update(detail);
      businessEmpty.hidden = !frozenRequirements.hidden;
      loadedRequirementKey = key;
    }
    catch(error){requirementError.textContent=error.message||String(error);requirementError.hidden=false;}
    finally{requirementsBusy=false;requirementRefresh.disabled=false;if(requirementKey!==key&&!requirements.closest('[role="tabpanel"]')?.hidden)void requirements.load();}
  };
  requirementRefresh.addEventListener('click',()=>void requirements.load(true));

  const resumeWithInput=document.createElement('button');
  resumeWithInput.type='submit';
  resumeWithInput.textContent='应用并继续开发';
  resumeWithInput.hidden=true;
  let inputReviewActive=false;

  function operation(label, fields, action, payload) {
    const form = document.createElement("form");
    const liveInput=["directions","queue"].includes(action);form.dataset.liveInput=String(liveInput);form.dataset.operation=action;
    let revision=0;form.addEventListener("input",()=>revision++);form.addEventListener("change",()=>revision++);
    for (const [name, title, type, initial] of fields) {
      const wrapper = document.createElement("label"); wrapper.textContent = title;
      const input = document.createElement(type === "textarea" ? "textarea" : "input");
      input.name = name; input.required = type !== "file" && !liveInput;
      if (type === "file") input.multiple = true;
      if (type !== "textarea") input.type = type;
      if (type === "number") { input.min = "1"; input.step = "1"; }
      input.value = initial ?? ""; wrapper.append(input); form.append(wrapper);
    }
    const button = document.createElement("button"); button.type="submit";button.textContent=label;form.append(button);
    const intake=action==='directions';
    const localError=document.createElement("p");
    const pendingPastes=new Set();
    let attachedFiles=[],lastSubmission;
    if(intake){
      form.className='workspace-composer-form';form.setAttribute('aria-label','更新任务需求');button.textContent='分析并加入队列';
      const text=form.elements.namedItem('text');text.rows=2;text.placeholder='输入或粘贴补充需求';text.closest('label').className='composer-text';
      const footer=document.createElement('div');footer.className='composer-controls';
      const picker=form.elements.namedItem('files'),fileLabel=picker.closest('label');
      picker.setAttribute('aria-label','图片或文档');fileLabel.className='composer-attachment';fileLabel.title='图片或文档';
      const editor=document.createElement('div'),attachments=document.createElement('ul');
      editor.className='composer-editor';
      attachments.className='composer-attachments';
      attachments.setAttribute('aria-label','待发送附件');
      attachments.setAttribute('aria-live','polite');
      const textLabel=text.closest('label');
      textLabel.before(editor);
      editor.append(attachments,textLabel);
      footer.append(fileLabel,button,resumeWithInput);
      form.append(footer);

      const preview=document.createElement('dialog'),previewTitle=document.createElement('h2');
      const previewImage=document.createElement('img'),previewError=document.createElement('p');
      const previewActions=document.createElement('div'),closePreview=document.createElement('button'),deleteImage=document.createElement('button');
      preview.className='composer-preview';
      preview.setAttribute('aria-label','图片预览');
      previewTitle.dataset.userContent='';
      previewError.textContent='无法预览此图片';
      previewImage.addEventListener('error',()=>{previewImage.hidden=true;previewError.hidden=false;});
      previewActions.className='composer-preview-actions';
      closePreview.type=deleteImage.type='button';
      closePreview.textContent='关闭预览';
      closePreview.autofocus=true;
      deleteImage.textContent='删除图片';
      previewActions.append(deleteImage,closePreview);
      preview.append(previewTitle,previewImage,previewError,previewActions);
      form.append(preview);
      let previewedAttachment;
      preview.addEventListener('close',()=>{
        if(preview.open)return;
        previewedAttachment=null;
        previewImage.removeAttribute('src');
      });
      closePreview.addEventListener('click',()=>preview.close());
      deleteImage.addEventListener('click',()=>{
        preview.close();
        removeAttachment(previewedAttachment);
      });

      function removeAttachment(attachment){
        const next=attachment.row.nextElementSibling||attachment.row.previousElementSibling;
        attachedFiles=attachedFiles.filter(item=>item!==attachment);
        attachment.row.remove();
        attachments.hidden=!attachedFiles.length;
        (next?.querySelector('button')||text).focus();
        revision++;
      }

      function addAttachments(files){
        if(!files.length)return;
        const added=files.map(file=>{
          const row=document.createElement('li'),name=document.createElement('span');
          const attachment={file,row};
          name.className='composer-file-name';
          name.dataset.userContent='';
          name.textContent=file.name;
          row.title=file.name;
          const extension=/\.([^.]+)$/.exec(file.name)?.[1].toLowerCase();
          const type=Object.hasOwn(previewTypes,extension)?previewTypes[extension]:null;
          const remove=document.createElement('button');
          remove.type='button';
          remove.className='composer-remove-file';
          remove.textContent='×';
          remove.setAttribute('aria-label',`移除附件 ${file.name}`);
          remove.addEventListener('click',()=>removeAttachment(attachment));
          if(type&&file.size&&file.size<=maxAttachmentBytes){
            const view=document.createElement('button'),thumbnail=document.createElement('img');
            view.type='button';
            view.className='composer-thumbnail';
            view.setAttribute('aria-label',`查看图片 ${file.name}`);
            thumbnail.alt='';
            thumbnail.hidden=true;
            thumbnail.addEventListener('error',()=>{thumbnail.hidden=true;});
            view.append(thumbnail,name);
            row.append(view,remove);
            const source=readAttachment(file.slice(0,file.size,type)).catch(()=>null);
            void source.then(url=>{
              if(!url)return;
              thumbnail.src=url;
              thumbnail.hidden=false;
            });
            view.addEventListener('click',async()=>{
              previewedAttachment=attachment;
              previewTitle.textContent=file.name;
              previewImage.alt=file.name;
              previewImage.hidden=previewError.hidden=true;
              previewImage.removeAttribute('src');
              preview.showModal();
              const url=await source;
              if(!preview.open||previewedAttachment!==attachment)return;
              if(url){previewImage.src=url;previewImage.hidden=false;}
              else previewError.hidden=false;
            });
          }else{
            row.append(name,remove);
          }
          return attachment;
        });
        attachedFiles=[...attachedFiles,...added];
        attachments.append(...added.map(item=>item.row));
        attachments.hidden=false;
        revision++;
      }

      attachments.hidden=true;
      picker.addEventListener('change',()=>{
        addAttachments([...picker.files]);
        picker.value='';
      });
      text.addEventListener('paste',event=>{
        const clipboard=event.clipboardData;
        const files=[...(clipboard?.files||[])];
        if(!files.length){
          for(const item of clipboard?.items||[]){
            const file=item.kind==='file'?item.getAsFile():null;
            if(file)files.push(file);
          }
        }
        if(!files.length){
          // Older WebKitGTK versions can omit bitmap data from the paste event.
          if(!event.isTrusted||!transport.readClipboardImage||clipboard?.getData('text/plain')||clipboard?.getData('text/html'))return;
          const paste=transport.readClipboardImage().then(bytes=>{
            if(pendingPastes.has(paste)&&bytes.byteLength){
              const file=new File([bytes],'clipboard-image.png',{type:'image/png'});
              addAttachments([file]);
            }
          }).catch(error=>{
            if(!pendingPastes.has(paste))return;
            localError.textContent=error.message||String(error);
            localError.hidden=false;
          }).finally(()=>pendingPastes.delete(paste));
          pendingPastes.add(paste);
          return;
        }
        event.preventDefault();
        const pasted=files.map(file=>{
          const extension=Object.hasOwn(imageExtensions,file.type)?imageExtensions[file.type]:null;
          if(extension&&!/\.[^.]+$/.test(file.name)){
            return new File([file],`${file.name||'clipboard-image'}.${extension}`,{type:file.type});
          }
          return file;
        });
        addAttachments(pasted);
      });
      form.addEventListener('reset',()=>{
        pendingPastes.clear();
        if(preview.open)preview.close();
        previewedAttachment=null;
        previewImage.removeAttribute('src');
        attachedFiles=[];
        attachments.replaceChildren();
        attachments.hidden=true;
        revision++;
      });
      form.addEventListener('keydown',event=>{
        if(!preview.open&&event.key==='Enter'&&(event.ctrlKey||event.metaKey)&&!event.isComposing){
          event.preventDefault();
          const submit=resumeWithInput.hidden?button:resumeWithInput;
          if(!submit.disabled)form.requestSubmit(submit);
        }
      });
    }
    const receipt=document.createElement("p");receipt.setAttribute("role","status");receipt.hidden=true;if(liveInput)form.append(receipt);
    if(localError){localError.setAttribute("role","alert");localError.hidden=true;form.append(localError);}
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const resume=event.submitter===resumeWithInput;
      if(form.dataset.submitting==='true'||(resume?resumeWithInput.disabled:button.disabled))return;
      const submittedAction=intake&&!resume?'review-input':action;
      form.dataset.submitting="true";
      button.disabled=true;
      if(intake)resumeWithInput.disabled=true;
      localError.hidden=true;receipt.hidden=true;
      let saved=false;
      try {
        if(pendingPastes.size)await Promise.all(pendingPastes);
        const submittedRevision=revision,values=payload(new FormData(form));
        if(resume){
          values.require_idle=true;
          values.attachments=await uploadFiles(attachedFiles.map(attachment=>attachment.file),transport);
        }else if(intake){
          if(!lastSubmission||lastSubmission.text!==values.text||lastSubmission.files!==attachedFiles){
            const id=[...crypto.getRandomValues(new Uint8Array(32))].map(n=>n.toString(16).padStart(2,'0')).join('');
            lastSubmission={text:values.text,files:attachedFiles,id};
          }
          values.id=lastSubmission.id;
          values.attachments=await uploadFiles(lastSubmission.files.map(attachment=>attachment.file),transport);
        }else if(liveInput){
          values.attachments=await uploadFiles([...form.elements.namedItem('files').files],transport);
        }
        const result=await transport.taskOperation(task.id, submittedAction, values);
        saved=true;
        if(liveInput)requirementRevision++;
        if(action==="budget"||action==="execution-settings")form.dataset.dirty="";
        if(resume){
          delete form.dataset.reviewId;
          if(revision===submittedRevision)form.reset();
          lastSubmission=null;
          if(result.application_error)throw new Error(result.application_error);
          receipt.hidden=false;
          receipt.textContent='补充需求已保存。';
          await transport.taskAction(task.id,'resume');
          receipt.textContent=result.status==='pending'
            ? '需求已保存，恢复后先处理已保留的报告。'
            : '需求已应用，已请求 Reviewer 重新规划。';
        }
        else if(intake){composer.dataset.reviewId=result.id;receipt.hidden=false;receipt.textContent='需求已保存，Reviewer 正在分析。分析完成后自动加入队列。';if(revision===submittedRevision)form.reset();lastSubmission=null;}
        else if(liveInput){receipt.hidden=false;receipt.textContent=result.pause_error||result.application_error||(result.pause_requested?"需求已保存，正在暂停":result.status==="pending"?(submittedAction==='queue'?"需求已保存，当前角色结束后加入队列尾部。":"需求已保存，当前角色结束后交给 Reviewer 拆解。"):submittedAction==='queue'?"已加入队列，执行前由 Reviewer 拆解。":"需求已保存，交由 Reviewer 重新拆解。");if(result.input?.created_at){const time=document.createElement("time"),date=new Date(result.input.created_at*1000);time.dateTime=date.toISOString();time.textContent=date.toLocaleString(document.documentElement.lang);receipt.append(" · ",time);}if(revision===submittedRevision){form.reset();}}
        await refresh(); }
      catch (error) {
        localError.textContent=(resume&&saved?'续跑未启动。':'')+(error.message||String(error));
        localError.hidden=false;
        if(resume&&saved)await refresh();
      }
      finally {
        form.dataset.submitting="";
        button.disabled=intake&&inputReviewActive;
        if(intake)resumeWithInput.disabled=false;
      }
    });
    operations.append(form);
    return form;
  }
  const composer=operation("追加需求", [["text", "补充或调整的需求", "textarea"], ["files", "图片或文档", "file"]], "directions", (data) => ({ text: data.get("text") }));
  const composerPanel=document.createElement('section');composerPanel.className='workspace-composer';composerPanel.setAttribute('aria-label','更新需求');
  const composerHeader=document.createElement('header'),composerTitle=document.createElement('h2'),reviewWaiting=document.createElement('button');
  composerTitle.textContent='更新任务需求';reviewWaiting.type='button';reviewWaiting.textContent='查看待补充事项';reviewWaiting.hidden=true;
  reviewWaiting.addEventListener('click',()=>{composerPanel.dispatchEvent(new CustomEvent('show-task-requirements',{bubbles:true}));waitingDecision.scrollIntoView({block:'nearest'});waitingDecision.focus();});
  composerHeader.append(composerTitle,reviewWaiting);composerPanel.append(composerHeader,composer);
  const waitingDecision=document.createElement('section'),waitingTitle=document.createElement('h2'),waitingReason=document.createElement('p'),editDecision=document.createElement('button');
  waitingDecision.className='waiting-decision';waitingDecision.setAttribute('aria-label','待补充事项');waitingDecision.tabIndex=-1;waitingDecision.hidden=true;
  waitingTitle.textContent='待补充事项';waitingReason.dataset.userContent='';editDecision.type='button';editDecision.textContent='填写决定与环境';
  editDecision.addEventListener('click',()=>{composerPanel.dispatchEvent(new Event('focus-requirement'));composer.elements.namedItem('text').focus();});
  waitingDecision.append(waitingTitle,waitingReason,editDecision);requirements.insertBefore(waitingDecision,requirementLayout);
  editRequirement.addEventListener('click',()=>{composerPanel.dispatchEvent(new Event('focus-requirement'));composer.elements.namedItem('text').focus();});
  const executionForm=operation("保存执行参数",executionFields,"execution-settings",()=>executionInput(executionForm));configureExecutionFields(executionForm);executionForm.addEventListener('input',()=>executionForm.dataset.dirty='true');
  const budgetForm=operation("更新运行上限", [["calls", "累计模型调用上限", "number", "1000"], ["minutes", "累计运行时间上限（分钟）", "number", "600"], ["storage", "项目存储上限（MB）", "number", "20480"], ["tokens","累计 Token 上限（0 为不限）","number","0"], ["cost","累计费用上限（美元，0 为不限）","number","0"],...resourceFields], "budget", (data) => ({ max_agent_calls: Number(data.get("calls")), max_runtime_seconds: Number(data.get("minutes")) * 60, max_storage_mb:Number(data.get("storage")),max_tokens:Number(data.get("tokens")),max_cost_usd:Number(data.get("cost")),...Object.fromEntries(resourceFields.map(([key])=>[key,Number(data.get(key))])) }));
  configureResourceFields(budgetForm);
  for(const name of ["tokens","cost"]){const input=budgetForm.elements.namedItem(name);input.min="0";input.required=false;input.step=name==="tokens"?"1":"0.00000001";input.max=name==="tokens"?"1000000000000":"1000000000";}
  budgetForm.addEventListener("input",()=>{budgetForm.dataset.dirty="true";});
  const usage=document.createElement("dl");usage.className="usage-metrics";usage.setAttribute("aria-label","模型用量");
  const usageValues=[];for(const label of ["已报告 Token","已报告费用（美元）"]){const group=document.createElement("div"),title=document.createElement("dt"),value=document.createElement("dd");title.textContent=label;group.append(title,value);usage.append(group);usageValues.push(value);}
  operation("调整检查", [["checks", "检查配置（编号与命令的 JSON 对象）", "textarea", "{}"]], "checks", (data)=>({checks:JSON.parse(data.get("checks"))}));
  const roleDetails=document.createElement("details");const roleSummary=document.createElement("summary");roleSummary.textContent="角色配置";
  const roles=document.createElement("form");roles.dataset.roleConfiguration="true";roleFields(roles,true);installRoleDiscovery(roles,transport);const saveRoles=document.createElement("button");saveRoles.type="submit";saveRoles.textContent="保存角色";const roleMessage=document.createElement("p"),roleError=document.createElement("p");roleMessage.setAttribute("role","status");roleError.setAttribute("role","alert");roleError.hidden=true;
  roles.append(saveRoles,roleMessage,roleError);roleDetails.append(roleSummary,roles);roleDetails.dataset.settingsSection="roles";
  let taskActive=false,rolesBusy=false;
  let priorRoles={};
  let refereeInherited=false,refereeEdited=false;
  const markRefereeEdited=event=>{
    if(event.target.closest('fieldset[data-role="referee"]'))refereeEdited=true;
  };
  roles.addEventListener("input",markRefereeEdited);
  roles.addEventListener("change",markRefereeEdited);
  roles.querySelector('[data-role-connection-toggle="referee"]').addEventListener("click",markRefereeEdited);
  const loadRoles=async()=>{
    if(!roleDetails.open)return;
    if(roles.dataset.loaded==='true'){await roles.refreshRoleModels?.();return;}
    roles.setAttribute("aria-busy","true");
    for(const input of roles.querySelectorAll("input,textarea,select,button"))input.disabled=true;
    try{const [detail,config]=await Promise.all([transport.taskOperation(task.id,"detail"),transport.serviceOperation("config")]);roles.resetRoleDiscovery();priorRoles=detail.workflow.config;roles.agentProviderExecutables=config?.providers||{};await mcpServers(roles,transport);
      if(config?.agent_catalog)applyModelCatalog(roles,config.agent_catalog);
      for(const role of ["worker","reviewer","referee"]){const value=priorRoles[role]||{};for(const [field,key] of [["program","program"],["model","model"],["provider","provider"],["backend","backend"],["effort","reasoning_effort"],["connection","connection_mode"]])roles.elements.namedItem(`${role}-${field}`).value=value[key]||(field==="provider"?"codex":field==="backend"?"claude":field==="connection"?'settings':"");roles.elements.namedItem(`${role}-provider`).dataset.previousProvider=roles.elements.namedItem(`${role}-provider`).value;for(const key of ['server','tool','arguments'])roles.elements.namedItem(`${role}-mcp-${key}`).value=key==='arguments'?JSON.stringify(value.mcp?.arguments||{prompt:'{prompt}'}):value.mcp?.[key]||'';syncMcpRole(roles,role);if(role==="referee"&&!priorRoles.referee)roles.elements.namedItem("referee-program").dataset.userEdited="true";}
      if(config?.agent_catalog)applyModelCatalog(roles,config.agent_catalog);
      await roles.discoverRolePrograms();
      refereeInherited=detail.workflow.referee_inherits_reviewer===true;
      refereeEdited=false;
      roles.dataset.loaded="true";
    }catch(error){report(error);}finally{roles.removeAttribute("aria-busy");for(const input of roles.querySelectorAll("input,textarea,select,button"))input.disabled=false;}
  };
  roleDetails.addEventListener("toggle",loadRoles);
  roles.addEventListener("submit",async(event)=>{
    event.preventDefault();if(rolesBusy)return;rolesBusy=true;for(const input of roles.querySelectorAll("input,select,textarea,button"))input.disabled=true;roleError.hidden=true;
    try{
      const value={worker:readRole(roles,"worker",priorRoles.worker),reviewer:readRole(roles,"reviewer",priorRoles.reviewer)};
      if(!refereeInherited||refereeEdited)value.referee=readRole(roles,"referee",priorRoles.referee);
      if(taskActive){
        roleMessage.textContent="等待当前角色结束并暂停，随后保存配置。当前输入已保留";
        await transport.taskAction(task.id,"pause");
        const deadline=Date.now()+120000;
        while(true){
          const current=(await transport.listTasks()).find(row=>row.id===task.id);
          if(!current)throw new Error("任务已移除，角色配置未保存");
          if(!["Running","Pausing","Stopping"].includes(current.status))break;
          if(Date.now()>deadline)throw new Error("任务尚未暂停，输入已保留。暂停完成后再次保存角色。");
          await new Promise(resolve=>setTimeout(resolve,500));
        }
      }
      await transport.taskOperation(task.id,"roles",value);
      if(Object.hasOwn(value,"referee"))refereeInherited=value.referee===null&&priorRoles.task_type==="code";
      if(refereeInherited){
        roles.dataset.loaded="";
        await loadRoles();
      }else{
        priorRoles={...priorRoles,...value};
      }
      refereeEdited=false;
      roleMessage.textContent="角色配置已保存，下次运行使用新配置";await refresh();
    }catch(error){roleError.textContent=error.message||String(error);roleError.hidden=false;}
    finally{rolesBusy=false;for(const input of roles.querySelectorAll("input,select,textarea,button"))input.disabled=false;saveRoles.textContent=taskActive?"暂停并保存角色":"保存角色";}
  });
  operation("激活已验收程序", [["source", "已验收程序绝对路径", "text"], ["destination", "安装目标绝对路径", "text"]], "activate", (data)=>({source:data.get("source"),destination:data.get("destination")}));
  operation("回滚已激活程序", [], "rollback", ()=>({}));
  const cacheCleanup=operation("清理空闲编译缓存", [], "cache-cleanup", ()=>({preview:false}));
  const queue=document.createElement("ol"),queueTitle=document.createElement("h3"),queueEmpty=document.createElement("p");queue.className="requirement-queue";queue.setAttribute('aria-label','后续需求队列');queueTitle.textContent='后续需求队列';queueEmpty.textContent='暂无后续需求';queueEmpty.className='requirement-queue-empty';operations.append(queueTitle,queue,queueEmpty);
  const configuration=document.createElement("details"),configurationTitle=document.createElement("summary");configurationTitle.textContent="运行与资源";configuration.dataset.settingsSection="runtime";configuration.append(configurationTitle);
  const configurationPause=document.createElement("button");configurationPause.type="button";configurationPause.textContent="暂停后调整运行配置";configurationPause.addEventListener("click",async()=>{configurationPause.disabled=true;try{await transport.taskAction(task.id,"pause");await refresh();}catch(error){report(error);}finally{configurationPause.disabled=false;}});configuration.append(configurationPause);
  const sectionTitles={
    'execution-settings':'角色执行参数',
    budget:'任务预算',
    activate:'程序安装与回滚',
  };
  for(const form of operations.querySelectorAll(':scope>form[data-live-input="false"]')){
    const title=sectionTitles[form.dataset.operation];
    if(title){
      const heading=document.createElement('h3');
      heading.textContent=title;
      form.prepend(heading);
    }
    configuration.append(form);
  }
  const detail = assignmentRecords(task,transport);
  const resources=resourcePanel(task,transport),preview=browserPanel(task,transport);
  const metering=document.createElement("details"),meteringTitle=document.createElement("summary");meteringTitle.textContent="用量与预算";metering.dataset.settingsSection="usage";metering.append(meteringTitle,metrics,usage);
  const requirementWorkspace=document.createElement('section'),requirementLinks=document.createElement('nav'),linksHeading=document.createElement('h3'),pageHeader=document.createElement('header'),pageBack=document.createElement('button'),pageTitle=document.createElement('h2');
  requirementWorkspace.className='requirement-workspace';requirementLinks.className='requirement-links';requirementLinks.setAttribute('aria-label','需求页面');pageHeader.className='requirement-page-header';pageBack.type='button';pageTitle.tabIndex=-1;pageHeader.append(pageBack,pageTitle);
  const requirementPages=new Map([['overview',[requirements,'需求总览']],['business',[businessRequirements,'业务需求与预期结果']],['plan',[approvals,'开发方案与验收确认']],['queue',[operations,'待处理与后续需求']],['analyses',[analysisHistory,'需求分析记录']],['source',[requirementSource,'完整需求与附件']]]),requirementButtons=new Map();
  let requirementPage='overview',reviewId=null,inputReviewKey='';
  linksHeading.textContent='处理与记录';requirementLinks.append(linksHeading);
  for(const [key,[node,label]] of requirementPages){
    if(key==='overview')continue;
    node.setAttribute('aria-label',label);
    if(key==='source'){requirementButtons.set(key,readRequirement);continue;}
    const button=document.createElement('button');button.type='button';button.textContent=label;button.addEventListener('click',()=>openRequirement(key));requirementLinks.append(button);requirementButtons.set(key,button);
  }
  requirementLinks.append(requirementStats);requirementLayout.append(requirementLinks);
  // Keep the shared approval loader and version checks; this workspace opens it as a page.
  approvals.open=true;approvals.querySelector(':scope>summary').hidden=true;
  requirementWorkspace.append(requirements,pageHeader,requirementError,businessRequirements,approvals,operations,analysisHistory,requirementSource);
  function renderRequirementPage(focus=false){
    if(reviewId&&![...analyses.children].some(row=>row.dataset.reviewId===reviewId))reviewId=null;
    requirementWorkspace.dataset.requirementPage=requirementPage;
    for(const [key,[node]] of requirementPages)node.hidden=key!==requirementPage;
    pageHeader.hidden=requirementPage==='overview';
    const refreshHeader=['source','business'].includes(requirementPage)?pageHeader:requirementHeader;if(requirementRefresh.parentNode!==refreshHeader)refreshHeader.append(requirementRefresh);
    pageTitle.textContent=reviewId?'需求分析详情':requirementPages.get(requirementPage)[1];pageBack.textContent=reviewId?'返回分析记录':'返回需求总览';
    for(const item of analyses.children){const selected=item.dataset.reviewId===reviewId;item.hidden=Boolean(reviewId)&&!selected;item.querySelector('.requirement-review-link').hidden=Boolean(reviewId);item.querySelector('.requirement-record-body').hidden=!selected;}
    analyses.hidden=!analyses.childElementCount;analysisEmpty.hidden=Boolean(analyses.childElementCount);
    if(focus){requirementWorkspace.closest('.workspace-content')?.scrollTo(0,0);pageTitle.focus();}
  }
  function openRequirement(name,id=null){requirementPage=name;reviewId=id;renderRequirementPage(name!=='overview');if(['source','business'].includes(name))void requirements.load();}
  pageBack.addEventListener('click',()=>{const previous=requirementPage;if(reviewId){const selected=[...analyses.children].find(row=>row.dataset.reviewId===reviewId);openRequirement('analyses');selected.querySelector('button').focus();}else{openRequirement('overview');requirementButtons.get(previous).focus();}});
  requirementWorkspace.showOverview=()=>openRequirement('overview');
  requirementWorkspace.showApproval=()=>openRequirement('plan');
  panel.append(progress,metering,resources,preview,diagnosticPanel(transport,task.id),acceptance,deliveries,requirementWorkspace,roleDetails,configuration,detail,composerPanel);
  if (drawings) panel.append(drawings);
  if (versions) panel.append(versions);
  panel.tick = next => {
    const workflow=next.workflow;if(!workflow)return;
    const accepted = workflow.deliveries.filter((row) => row.kind === "accepted");
    const repositoryNames=Object.keys(workflow.repositories||{});if(!repositoryNames.length)repositoryNames.push("main");
    const multipleRepositories=repositoryNames.length>1;
    const stage = { plan: "Reviewer 规划", spec_check: "需求基线检查", plan_assignments: "Worker 拆解", coverage: "独立覆盖审核", execute: "Worker 执行", verify: "客观检查", review: "Reviewer 审查", rebuttal: "问题回应", arbitrate: "争议裁决", arbitration_check: "争议检查复验", integrate: "合入回归", recover: "Referee 仲裁", waiting: "等待恢复条件", done: "派单已接收" }[workflow.phase] || workflow.phase;
    const elapsed=(workflow.total_usage?.seconds??workflow.elapsed_seconds)+(["Running","Pausing","Stopping"].includes(next.status)&&workflow.active_since?Math.max(0,Date.now()/1000-workflow.active_since):0);
    for(const [position,value] of [accepted.length,workflow.total_usage?.calls??workflow.calls,`${Math.round(elapsed)} s`,(workflow.requirement_queue||[]).length].entries()){if(metricValues[position].textContent!==String(value))metricValues[position].textContent=String(value);}
    const completed = accepted.length && accepted.every((row) => row.available) ? "已完成独立验收" : "审查已接收，尚有检查缺口";
    const waiting=automaticRecoveryPending(next), recovery=workflow.recovery_wait;
    const probeTime=waiting&&recovery.next_probe_at?new Date(recovery.next_probe_at*1000):null;
    const probeLabel=probeTime&&!Number.isNaN(probeTime.valueOf())?` · 下次探测 ${probeTime.toLocaleTimeString(document.documentElement.lang)}`:"";
    const waitReason=waiting?(recovery.last_error||recovery.condition):"";
    const text = `${multipleRepositories?`${workflow.repository} · `:""}${next.status === "Succeeded" ? completed : stage} ${workflowStepId(workflow) || ""} · ${workflow.total_usage?.calls??workflow.calls} 次调用 · ${Math.round(elapsed)} 秒${workflow.error ? ` · ${workflow.error}` : ""}${probeLabel}${waitReason&&waitReason!==workflow.error?` · ${waitReason}`:""}`;
    if(progress.textContent!==text)progress.textContent=text;
  };
  panel.update = (next) => {
    taskActive=["Running","Pausing","Stopping"].includes(next.status);
    if(!rolesBusy)saveRoles.textContent=taskActive?"暂停并保存角色":"保存角色";
    configurationPause.hidden=!taskActive;configurationPause.disabled=next.status==="Pausing"||next.status==="Stopping";
    progress.dataset.taskState=next.status;
    const workflow = next.workflow;
    if (!workflow) return;
    requirementKey=JSON.stringify([workflow.updated_at,workflow.pending_inputs,workflow.requirement_queue,workflow.input_reviews,requirementRevision]);if(requirements.isConnected&&!requirements.closest('[role="tabpanel"]')?.hidden)void requirements.load();
    const nextReviewKey=JSON.stringify(workflow.input_reviews||[]);if(nextReviewKey!==inputReviewKey){inputReviewKey=nextReviewKey;analyses.replaceChildren(...(workflow.input_reviews||[]).map(row=>{
      const item=document.createElement('li'),details=document.createElement('section'),title=document.createElement('button'),original=document.createElement('p'),result=document.createElement('p'),error=document.createElement('p'),time=document.createElement('time');
      item.dataset.reviewId=row.id;title.type='button';title.className='requirement-review-link';title.addEventListener('click',()=>openRequirement('analyses',row.id));details.className='requirement-record-body';title.textContent=({analyzing:'Reviewer 正在分析',queued:'分析完成，已加入队列',failed:'分析未完成'})[row.status]||row.status;time.dateTime=new Date(row.created_at*1000).toISOString();time.textContent=new Date(row.created_at*1000).toLocaleString(document.documentElement.lang);original.textContent=row.original_text;original.dataset.userContent='';result.textContent=row.summary||'';result.dataset.userContent='';error.textContent=row.error||'';error.setAttribute('role','alert');error.hidden=!row.error;title.setAttribute('aria-label',title.textContent);const preview=document.createElement('span');preview.className='requirement-review-preview';preview.dataset.userContent='';preview.textContent=row.summary||row.original_text;title.append(preview);details.append(time,original,result,error);
      if(row.requirements?.length){const list=document.createElement('ul');for(const text of row.requirements){const entry=document.createElement('li');entry.textContent=text;entry.dataset.userContent='';list.append(entry);}details.append(list);}
      if(row.status==='analyzing'){const cancel=document.createElement('button');cancel.type='button';cancel.textContent='取消分析';cancel.addEventListener('click',async()=>{cancel.disabled=true;try{await transport.taskOperation(task.id,'cancel-input-review');}catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;}});details.append(cancel);}
      if(row.status==='failed'){const retry=document.createElement('button');retry.type='button';retry.textContent='重试分析';retry.addEventListener('click',async()=>{retry.disabled=true;try{await transport.taskOperation(task.id,'retry-input-review',{id:row.id});await refresh();}catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;}finally{retry.disabled=false;}});details.append(retry);}
      item.append(title,details);return item;
    }));}
    const latest=(workflow.input_reviews||[]).find(row=>row.id===composer.dataset.reviewId);if(latest){const status=composer.querySelector('[role="status"]');status.hidden=false;status.textContent=latest.status==='queued'?'Reviewer 已完成分析，需求已加入队列。':latest.status==='failed'?'Reviewer 分析未完成。原始需求已保留，可在需求页重试。':'Reviewer 正在分析，完成后自动加入队列。';}
    inputReviewActive=(workflow.input_reviews||[]).some(row=>row.status==='analyzing');composer.querySelector('[type="submit"]').disabled=inputReviewActive||composer.dataset.submitting==='true';
    resumeWithInput.hidden=!['Failed','Paused','Stopped','Interrupted'].includes(next.status)
      && !(next.status==='Pending'&&workflow.calls>0);
    resumeWithInput.disabled=composer.dataset.submitting==='true';
    const decisionWait=workflow.phase==='waiting'&&workflow.recovery_wait?.probe?.kind==='configuration_changed';
    waitingDecision.hidden=reviewWaiting.hidden=!decisionWait;
    for(const [index,count] of [(workflow.pending_inputs||[]).length,(workflow.requirement_queue||[]).length,(workflow.input_reviews||[]).length].entries()){
      if (requirementCounts[index].textContent !== String(count)) requirementCounts[index].textContent = String(count);
    }
    const stateLabel=decisionWait?'等待补充决定或执行环境':workflow.plan_approval?.status==='plan_pending'?'执行方案待确认':taskActive?'正在处理当前需求':'可补充或调整需求';
    if (requirementState.dataset.label !== stateLabel) {
      requirementState.dataset.label = stateLabel;
      requirementState.textContent = stateLabel;
    }
    waitingReason.textContent=decisionWait?(workflow.recovery_wait.condition||workflow.error||'请补充任务所需的决定或执行环境。'):'';
    composer.elements.namedItem('text').placeholder=decisionWait?'填写业务决定、可观察预期和可用执行环境':'输入或粘贴补充需求';
    acceptance.update(workflow.acceptance);approvals.update(workflow.plan_approval);resources.update(workflow);preview.update(workflow);
    const meter={...(workflow.provider_usage||{}),...(workflow.total_usage||{})};
    for(const [index,key,missing] of [[0,"tokens","unknown_token_turns"],[1,"cost_usd","unknown_cost_turns"]]){
      const known=meter[key],unknown=meter[missing]||0;
      const amount=known==null?"未采集":Number(known).toLocaleString(document.documentElement.lang,{maximumFractionDigits:index===0?0:8});
      usageValues[index].textContent=unknown?known?`${amount}（另有 ${unknown} 次未报告）`:`未报告（${unknown} 次）`:amount;
    }
    if(!executionForm.dataset.dirty&&!executionForm.contains(document.activeElement)){for(const [name] of executionFields){const key=name==='max_output_mb'?'max_output_bytes':name;if(workflow.execution_policy?.[key]!=null)executionForm.elements.namedItem(name).value=String(workflow.execution_policy[key]/(name==='max_output_mb'?1048576:1));}}
    if(!budgetForm.dataset.dirty&&!budgetForm.contains(document.activeElement)){
      for(const [name,value] of [["calls",workflow.max_agent_calls],["minutes",workflow.max_runtime_seconds/60],["storage",workflow.max_storage_mb],["tokens",workflow.max_tokens??0],["cost",workflow.max_cost_usd??0],...resourceFields.map(([key])=>[key,workflow[key]??0])])if(value!=null)budgetForm.elements.namedItem(name).value=String(value);
    }
    panel.tick(next);
    deliveries.update(next);
    detail.update(next);
    drawings?.update(workflow.deliveries);
    versions?.update(workflow.deliveries);
    pending.replaceChildren(...(workflow.pending_inputs||[]).map(row=>{const item=document.createElement("li"),text=document.createElement("span"),time=document.createElement("time");item.dataset.inputId=String(row.id);text.dataset.userContent="";text.textContent=row.text;const date=new Date(row.created_at*1000);time.dateTime=date.toISOString();time.textContent=date.toLocaleString(document.documentElement.lang);item.append(row.action==="queue"?"待加入后续队列：":"待应用：",text,time);return item;}));pending.hidden=pendingTitle.hidden=!pending.childElementCount;
    queue.replaceChildren(...(workflow.requirement_queue||[]).map((row,index,rows)=>{
      const item=document.createElement("li"),header=document.createElement("header"),number=document.createElement("strong"),actions=document.createElement("div"); const text=document.createElement("p");number.textContent=`排队 ${index+1}`;actions.className='requirement-queue-actions';header.append(number);text.dataset.userContent="";text.textContent=row.review?.summary||row.text;item.append(header,text);
      if(row.review){const reviewed=document.createElement('section'),heading=document.createElement('h4'),original=document.createElement('p');heading.textContent='Reviewer 分析与原始需求';original.textContent=row.review.original_text||'';original.dataset.userContent='';const list=document.createElement('ul');for(const text of row.review.requirements||[]){const line=document.createElement('li');line.textContent=text;line.dataset.userContent='';list.append(line);}reviewed.append(heading,list,original);item.append(reviewed);}
      const created=row.legacy_at?new Date(row.legacy_at):row.created_at?new Date(row.created_at*1000):null;
      if(created&&!Number.isNaN(created.valueOf())){const timestamp=document.createElement("time");timestamp.dateTime=created.toISOString();timestamp.textContent=created.toLocaleString(document.documentElement.lang);header.append(timestamp);}
      for(const [label,action,payload] of [["上移","queue-move",{from:index,to:index-1}],["下移","queue-move",{from:index,to:index+1}],["移除","queue-remove",{index}]]) {
        if ((label==="上移"&&index===0)||(label==="下移"&&index===rows.length-1)) continue;
        const button=document.createElement("button");button.type="button";button.textContent=label;
        button.addEventListener("click",async()=>{try{await transport.taskOperation(task.id,action,payload);await refresh();}catch(error){report(error);}});actions.append(button);
      }item.append(actions);return item;
    }));
    queue.hidden=!queue.childElementCount;queueEmpty.hidden=Boolean(queue.childElementCount);
    renderRequirementPage();
    for (const button of [...operations.querySelectorAll("button"),...configuration.querySelectorAll("form button"),...cacheCleanup.querySelectorAll('button')]){const form=button.closest("form");button.disabled=form?.dataset.submitting==="true"||form?.getAttribute("aria-busy")==="true"||(["Running", "Pausing", "Stopping"].includes(next.status)&&form?.dataset.liveInput!=="true");}
  };
  panel.update(task);
  return panel;
}
