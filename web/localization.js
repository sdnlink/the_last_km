// Reuse the compatibility console's catalog; logs, reports and user input stay original.
import messages from "./translations.js";
const extra={"新建任务":"New task","加入后续队列":"Queue requirements","需求":"Requirements","任务类型":"Task type","执行器":"Agents","需求与执行配置":"Requirements and execution","交付类型":"Delivery type","代码":"Code","文档":"Documentation","服务":"Service","部署":"Deployment","其他":"Other","AI 开发任务":"AI development task","命令任务":"Command task","新建开发任务":"New development task","新建命令任务":"New command task","累计运行时间上限（分钟）":"Total runtime limit (minutes)","累计模型调用上限":"Total model call limit","项目存储上限（MB）":"Project storage limit (MB)","项目绝对路径":"Absolute project path","执行器绝对路径":"Absolute agent executable","模型":"Model","推理强度":"Reasoning effort","默认":"Default","每项验收后合回原分支":"Merge into the source branch after each acceptance","派单与审查记录":"Assignments and reviews","角色配置":"Role configuration","保存角色":"Save roles","启动预览":"Start preview","停止预览":"Stop preview","打开预览":"Open preview","项目内静态页面目录":"Static page directory in project","资源使用":"Resource usage","导入旧任务":"Import legacy task","旧版任务记录":"Legacy task records","旧任务运行目录":"Legacy run directory","配置原生续接任务":"Configure native continuation","清理空闲编译缓存":"Clean idle build caches","更新运行上限":"Update limits","调整检查":"Update checks","激活已验收程序":"Activate accepted executable","回滚已激活程序":"Roll back executable","已验收程序绝对路径":"Accepted executable path","安装目标绝对路径":"Installation destination","当前交付后执行的需求":"Requirements after the current delivery","补充或调整的需求":"Additional or revised requirements","图片或文档":"Images or documents","执行器类型":"Agent type","检查配置（编号与命令的 JSON 对象）":"Checks (JSON object of IDs and commands)","验收命令（每行一条，可选）":"Acceptance commands (optional, one per line)","累计用量":"Total usage","已验收交付":"Accepted deliveries"};
const catalog={...messages,...extra};
const excluded=".log-output,.workflow-detail,.task-heading,.task-button,.module-title,[data-user-content],textarea,script,style";
export function initializeLocalization(){
  const select=document.querySelector("#language-select");const originals=new WeakMap();const attributes=new WeakMap();
  let language="zh-CN";try{language=localStorage.getItem("auto-monitor.locale")==="en"?"en":"zh-CN";}catch{}
  const translate=(text)=>language==="en"?(catalog[text.trim()]?text.replace(text.trim(),catalog[text.trim()]):text):text;
  function update(){
    document.documentElement.lang=language;select.value=language;
    const walker=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);
    while(walker.nextNode()){
      const node=walker.currentNode;if(node.parentElement?.closest(excluded))continue;
      const prior=originals.get(node);const source=prior&&node.data===prior.rendered?prior.source:node.data;
      const rendered=translate(source);originals.set(node,{source,rendered});if(node.data!==rendered)node.data=rendered;
    }
    for(const node of document.querySelectorAll("[aria-label],[title],[placeholder]")){
      if(node.closest(excluded))continue;let saved=attributes.get(node);if(!saved){saved={};attributes.set(node,saved);}
      for(const name of ["aria-label","title","placeholder"]){if(!node.hasAttribute(name))continue;const value=node.getAttribute(name),prior=saved[name];const source=prior&&value===prior.rendered?prior.source:value;const rendered=translate(source);saved[name]={source,rendered};if(value!==rendered)node.setAttribute(name,rendered);}
    }
  }
  let queued=false;new MutationObserver((records)=>{
    if(records.every((record)=>(record.target.nodeType===Node.ELEMENT_NODE?record.target:record.target.parentElement)?.closest(excluded)))return;
    if(!queued){queued=true;requestAnimationFrame(()=>{queued=false;update();});}
  }).observe(document.body,{subtree:true,childList:true,characterData:true,attributes:true,attributeFilter:["aria-label","title","placeholder"]});
  select.addEventListener("change",()=>{language=select.value;try{localStorage.setItem("auto-monitor.locale",language);}catch{}update();});update();
}
