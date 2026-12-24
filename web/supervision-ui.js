// AM-CONTRACT CHAT_TOOL_TIMELINE: AI对话活动复用执行时间轴：所属消息created_at标注对话开始时间，无效显示未知；纯文本状态命令预览与全文详情，Map原位更新保留open/焦点/两pre阅读位置，沿原单feed跟随与输入协议；验收CHATSTYLE1/TIME1/DETAIL1/PRESERVE1。
// AM-CONTRACT SINGLE_COMPOSER: 同一button按有效草稿与运行状态切发送或停止，停止仅loading禁用且busy优先cancel否则task stop，发送保留排队/版本/草稿/失败语义，输入回填与状态同步、原错误可见；验收COMPOSER1/PRESERVE1。
// AM-CONTRACT CONTINUE_UI: 输入沿冻结签名，约束：available=agent且(!readOnly或can_continue)，发送pending.revision=currentRevision，刷新冲突保留草稿；移除chat-role可见节点与引用，正文p aria-label=助手回复；保留正文、工具步骤、队列状态和错误重试；异步返回继续既有session/state/view防旧响应覆盖，发送成功后才清同文草稿。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
// AM-CONTRACT CHAT_RENDER: 输入沿冻结签名，职责：busy时继续显示发送和停止，提交新消息乐观显示queued，保留用户正在输入的下一条草稿；按实际activities增量创建details/summary和纯文本命令输出，保留展开状态及阅读位置；显示排队/执行中/成功/失败/中断/未知，移除修正报告按钮，具体错误包括超限原文可查看。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_LAYOUT: 输入沿冻结签名，职责：人工对话区成为统一feed的永久子节点，切执行视图不会隐藏消息；去掉依赖顶部AI按钮的导航，原菜单和底部输入可打开对话。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT SMOOTH_RENDER: 输入沿现有签名和任务版本，输出保留完整正文、原错误及会话状态；发送即时反馈、按id增量更新，轮询串行且随隐藏停止；失败保留草稿和幂等id，绑定错误明确指引且不放行。验收SMOOTH1、SMOOTH2、FULL1
// AM-CONTRACT LIVE_RENDER: 沿原会话与角色输出协议提供实时助手正文，输入按签名，保留旧数据、取消、失败与预算，文件错误明确返回。验收LIVE1、LIVE2
// AM-CONTRACT FEED_LAYOUT: 接收既有任务DOM与接口，执行区单一消息流，程序左侧人工右侧，会话管理经任务操作popover；保留草稿、错误、取消和原持久化协议。验收FEED1、FEED2
// AM-CONTRACT FEED_CHAT: 接收既有任务DOM与接口，执行区单一消息流，程序左侧人工右侧，会话管理经任务操作popover；保留草稿、错误、取消和原持久化协议。验收FEED1、FEED2
// AM-CONTRACT MERGED_WORKSPACE: 接收原任务DOM和chat对象，输出执行与对话连续共享的滚动工作区；去除底部切换，保留输入、修正和草稿，AI入口展开聚焦、收起折叠记录。验收MERGE1、MERGE2
// AM-CONTRACT MERGED_HISTORY: 接收原任务与transport，输出右侧人工消息和左侧AI角色回复；统一容器恢复滚动，原失败、步骤、重试及会话接口保持。验收MERGE2
// AM-CONTRACT COMPOSER_LAYOUT: 接收既有任务DOM与chat对象，输出正文上置、工具栏下置的单输入卡片；保留切换、草稿与Enter/IME提交语义，取消按钮留在工具栏。验收COMPOSER1、COMPOSER2
// AM-CONTRACT COMPOSER_CONTROLS: 接收既有任务、transport和回调，输出模型与推理选择及发送/停止工具栏；controls仅控制submit并同步busy可见性，失败保留草稿与原错误。验收COMPOSER1、COMPOSER3
// AM-CONTRACT AI_COMPOSER: AI_COMPOSER 输入沿现有签名，统一AI输入并保存本轮模型和推理配置，需求与管理经原入口处理，失败保留草稿、证据和累计预算，运行期保持单写入者。验收AIINPUT1、AIINPUT2、AIINPUT3
// AM-CONTRACT AI_CHAT: AI_CHAT 输入沿现有签名，统一AI输入并保存本轮模型和推理配置，需求与管理经原入口处理，失败保留草稿、证据和累计预算，运行期保持单写入者。验收AIINPUT1、AIINPUT2、AIINPUT3
// AM-CONTRACT NAV_GUIDE: 接收任务状态，停止时展示原因与四步恢复指引，复用已有诊断、选择、版本与授权接口；失败仍沿原错误显示，人工停止沿运行入口继续。验收NAV3
// AM-CONTRACT CTX_UI: 输入既有会话消息及失败记录，渲染超限标签与重试按钮；点击恢复原问题并聚焦输入，由用户重发；普通失败沿既有显示，不自动调用或恢复任务。验收CTX4
// AM-CONTRACT ER11: 输入沿既有任务和候选绑定，渲染Referee方案列表，固定action映射配置菜单/证据/恢复/等待；用户选择grant展示一次额度及reason，读取recovery-status revision提交，成功提示点击运行。；拒绝未知action，不执行建议中的命令；无Referee打开角色配置，老诊断步骤保持且可重新生成。；resume_wait操作调用既有resume-wait，再提示运行；错误和版本冲突原文显示。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT taskChatWorkspace: 接收原任务页面和chat节点，将历史与操作迁入工作区，复用单一输入及显隐生命周期，关闭返回需求用途，保留草稿。验收CHATCOMPACT、CHATBEHAVIOR。
// AM-CONTRACT taskChatDialog: 接收任务和transport，创建会话工具栏内的刷新与收起按钮，删除重复标题和上下文，沿原读取及错误重试处理，保留会话持久化。验收CHATCOMPACT、CHATBEHAVIOR。
// AM-CONTRACT CHAT_CONFIRM: taskChatDialog用history内联确认替换window.confirm；绑定session/currentRevision，取消不写入，切换或版本变化失效，busy/loading拒绝重复，失败保留原数据并可重试。输入为所属任务原状态和transport，输出为同一task-chat正式操作与内联提示，create沿原直接提交。验收CONF1、CONF2。
// AM-CONTRACT CHAT_UI: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 增加会话选择框、新建、删除与清理按钮和压缩状态；读取时携session，发送包含session；会话切换保存各自输入和scroll，解析回包只更新对应会话，隐藏停止轮询。；新建生成UUID、确认后删除/清理，错误保留旧选择与草稿；刷新保留所选，无效选择提示重选。已失败问题提供重试，把原文放回输入并使用新消息ID；旧故障read_only禁止发送。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_INLINE_LAYOUT: 工作内容、恢复区及原需求输入保留在同一全宽工作区，AI组件作为其下方同列区域；删除分隔条与窄屏切换。 打开/关闭只切换AI区域可见性、trigger展开状态和既有轮询生命周期，保留DOM草稿；打开聚焦AI输入，关闭回到入口。 setVisible绑定页面可见与打开状态，showEditor展开恢复区但不隐藏内容或关闭AI。 输入为所属任务已有DOM和接口，输出为原位组件；错误沿既有alert保留，发送权限、版本和预算校验沿现有逻辑。
// AM-CONTRACT CHAT_INLINE_UI: 头部保留关闭按钮，独立details记录区含summary、会话管理、压缩状态和既有消息log；输入、上下文、错误与发送状态留在记录区外。 summary用原生details键盘语义独立展开折叠，打开恢复记录滚动位置，关闭保存位置；折叠时轮询仅在AI分析中保持，关闭整个AI停止。 发送合法问题时自动展开记录，既有发送、重试、取消及管理回包处理保持；历史get不强制展开，刷新和会话选择保留各自草稿及历史。 输入为所属任务已有DOM和接口，输出为原位组件；错误沿既有alert保留，发送权限、版本和预算校验沿现有逻辑。
// AM-CONTRACT SHARED_LAYOUT: 工作区只移入内容，原需求composer作为共享输入容器移入chat；新用途select放共享header，AI form作为兄弟表单放入容器。 切用途仅隐藏原表单、不销毁；需求草稿附件和AI会话草稿独立保留；打开AI切用途并聚焦，关闭AI切回需求，记录区域隐藏。 共享容器setInputMode接管当前表单显隐；导航调用syncInput保留用途，显式展开收起控制当前用途；需求focus自定义事件切需求并聚焦。 输入为所属任务现有DOM，输出为单一可见输入；用途切换不提交或清理，错误保留原表单与草稿。
// AM-CONTRACT SHARED_CHAT: AI表单查找改为明确data-chat-form，避免共享需求form先出现导致误绑定；controls与发送逻辑仅作用AI表单。 保留所有会话逻辑及记录区域，AI重试点击前切询问用途并聚焦，折叠记录不影响需求表单。 输入为所属任务现有DOM，输出为单一可见输入；用途切换不提交或清理，错误保留原表单与草稿。
// AM-CONTRACT WORK_HISTORY_LAYOUT: 取chat.history原记录节点和刷新按钮移入task-work-area独立section，标题由textContent显示AI对话记录及当前任务名/id；工作内容、日志保持原节点。 AI打开时展开记录并切AI用途，关闭只切需求用途，工作区历史继续可见；所属任务页面可见状态沿原布局生命周期传递。 输入为当前任务原节点，输出为独立具名历史区域；迁移不复制或清理持久化数据，错误保留原文。
// AM-CONTRACT WORK_HISTORY_CHAT: 创建时捕获history引用，get先查dialog再查history，使移出后的消息、会话、压缩、状态、错误仍访问原节点；将reason/status/error移到history以便关闭AI后查看操作结果。 公开dialog.history供布局迁移；刷新函数显式force参数用于手动刷新和历史会话选择，默认轮询仍仅visible；定时回调必须无参调用避免timer事件误作为force。 history打开时发起一次force刷新、恢复滚动，手动刷新一次不激活已停止轮询；发送、会话管理与重试沿原接口，重试打开AI并填回问题；update同步历史标题归属。 输入为当前任务原节点，输出为独立具名历史区域；迁移不复制或清理持久化数据，错误保留原文。
// AM-CONTRACT SWITCH_LAYOUT: 迁移history和原header/context/actions到上方AI区域，底部aside仅共享composer；保留所有原节点。 select(value)同时切输入用途、historyArea.hidden、workspace-content.hidden及editor.hidden；editor以有open dialog判断返回时是否显示；页面导航showEditor调用select(false)，修正报告仍沿既有入口。 底部用途选项名需求/AI对话；change需求调用select(false)，focus-requirement同样切需求并聚焦。AI打开展开history，关闭返回任务区。 共享composer监听textarea keydown，仅普通Enter且非Shift/ctrl/meta/alt、非isComposing/keyCode229、未defaultPrevented时preventDefault；找到所属form可见提交按钮，启用时requestSubmit(button)，禁用不提交；其余组合键沿原处理器。Shift Enter原生换行。 CSS令上方AI区和任务区各自占满同一flex空间，hidden规则避免被display覆盖；取消上下堆叠最小高度争抢。草稿和历史滚动原节点保存，测试忙碌/失败/空输入/IME。 输入为当前任务原节点，输出为用途同步的唯一工作区；表单校验失败保留原草稿和错误，不提交隐藏用途。
// AM-CONTRACT SWITCH_CHAT: 保留history和移出dialog的操作节点引用，get能查原引用容器；发送、会话、压缩、取消及失败状态沿已有协议。 history标题显示任务名/id；展开/手动刷新/会话切换继续当前task读取，错误原文，隐藏输入不清理；轮询按当前可见AI区域停止恢复。 输入为当前任务原节点，输出为用途同步的唯一工作区；表单校验失败保留原草稿和错误，不提交隐藏用途。
// AM-CONTRACT REPLAN_CHAT: 删除AI重复replan按钮、controls赋值、监听；保持原函数签名。 滚动使用dialog.workspaceHistory外层容器；记录折叠/展开、渲染消息跟随、切会话草稿、新建、setVisible隐藏恢复全部读取写入同一外层scrollTop。原消息节点只承载内容，错误与会话原接口不变。 输入为所属任务已有DOM及状态，输出为单一操作入口和外层滚动。失败沿原错误与版本校验，保留会话与草稿。
// AM-CONTRACT FLAT_LAYOUT: 沿现有chat.workspaceHistory外层引用，移入历史操作节点保持原节点。CSS historyArea唯一overflow:auto，work外层overflow:hidden，消息取消max-height/overflow；history取消卡片边框背景，details展开语义保留。 输入为所属任务已有DOM及状态，输出为单一操作入口和外层滚动。失败沿原错误与版本校验，保留会话与草稿。
// One scoped schedule form, executed by the native application.
function fields(form,disabled=false){
  let zone="UTC";try{zone=Intl.DateTimeFormat().resolvedOptions().timeZone||zone;}catch{}
  for(const [name,title,value,max] of [["cron","巡检频率（Cron）","*/15 * * * *",120],["timezone","时区",zone,80]]){
    const label=document.createElement("label"),input=document.createElement("input");label.textContent=title;input.name=name;input.value=value;input.defaultValue=value;input.required=true;input.maxLength=max;input.disabled=disabled;label.append(input);form.append(label);
  }
}
export function supervisionPanel(transport,taskId=null,changed=()=>{}){
  const panel=document.createElement("details"),summary=document.createElement("summary"),form=document.createElement("form"),status=document.createElement("p"),error=document.createElement("p"),next=document.createElement("time"),last=document.createElement("p"),actions=document.createElement("div");
  panel.className="supervision-panel";panel.dataset.supervisionScope=taskId||"global";
  summary.textContent=taskId?"定时巡检":"全局巡检";status.setAttribute("role","status");status.textContent="尚未读取日程";
  error.setAttribute("role","alert");error.hidden=true;next.hidden=true;last.hidden=true;actions.className="form-actions";
  fields(form);const save=document.createElement("button"),toggle=document.createElement("button"),refresh=document.createElement("button");save.type="submit";toggle.type=refresh.type="button";save.textContent="保存日程";refresh.textContent="刷新日程";toggle.hidden=true;
  const note=document.createElement("p");note.textContent="程序运行期间自动巡检；关闭后停止执行。";actions.append(save,toggle,refresh);form.append(actions);panel.append(summary,status,next,last,note,form,error);
  let current=null,busy=false,loaded=false,creationError="";
  const labels={unconfigured:"尚未启用",active:"巡检已启用",paused:"巡检已暂停",expired:"日程已到期",completed:"日程已结束",unavailable:"巡检服务不可用"};
  const operation=(payload)=>taskId?transport.taskOperation(taskId,"supervision",payload):transport.serviceOperation("supervision",payload);
  async function update(payload={}){
    if(busy)return;busy=true;error.hidden=true;form.setAttribute("aria-busy","true");for(const control of form.querySelectorAll("input,button"))control.disabled=true;
    try{
      current=await operation(payload);loaded=true;status.textContent=labels[current.status]||current.status;
      changed(current);
      for(const key of ["cron","timezone"])if(current[key])form.elements.namedItem(key).value=current[key];
      toggle.hidden=!["active","paused"].includes(current.status);toggle.textContent=current.status==="paused"?"恢复巡检":"暂停巡检";
      const date=current.next_run_at?new Date(current.next_run_at):null;next.hidden=!date||Number.isNaN(date.valueOf());
      if(!next.hidden){next.dateTime=date.toISOString();next.textContent=`下次巡检 ${date.toLocaleString(document.documentElement.lang,{timeZone:current.timezone})}`;next.title=current.timezone;}
      const report=current.last_report;last.hidden=!report?.inspected_at;
      if(!last.hidden){const tasks=report.tasks||[];const attention=report.attention||[];const changes=report.changes||[];last.textContent=`上次巡检 ${new Date(report.inspected_at).toLocaleString(document.documentElement.lang,{timeZone:current.timezone})} · ${tasks.length} 项任务 · ${changes.length} 项有变化${attention.length?` · ${attention.length} 项需关注：${attention.map(row=>`${row.name||row.id}（${row.reason||row.status}）`).join("；")}`:""}`;}
      if(current.id&&current.status!=="unavailable")creationError="";
      if(current.error||creationError){error.textContent=creationError||current.error;error.hidden=false;}
    }catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;status.textContent="日程操作未完成，请刷新核对";}
    finally{busy=false;form.removeAttribute("aria-busy");for(const control of form.querySelectorAll("input,button"))control.disabled=false;}
  }
  form.addEventListener("submit",event=>{event.preventDefault();void update({action:"save",...Object.fromEntries(new FormData(form))});});
  toggle.addEventListener("click",()=>{if(current)void update({action:current.status==="paused"?"resume":"pause"});});
  refresh.addEventListener("click",()=>void update());panel.addEventListener("toggle",()=>{if(panel.open&&!loaded)void update();});
  panel.showCreationFailure=(message)=>{creationError=message;panel.open=true;error.textContent=message;error.hidden=false;};
  return panel;
}

// Live task state comes from the shared event-driven task refresh.
export function taskMonitorPanel(task,transport,followup){
  const panel=document.createElement('details');
  panel.className='task-monitor';panel.dataset.settingsSection='monitor';
  panel.innerHTML='<summary>监控与恢复</summary><p data-live role="status"></p><div data-diagnosis hidden><label class="monitor-switch"><input type="checkbox" disabled> 任务失败时自动生成 AI 建议</label><p data-setting-error role="alert" hidden></p><section data-failure hidden><h3>当前异常</h3><p data-reason></p><div class="form-actions"><button type="button" data-analyze>生成 AI 建议</button><button type="button" data-correct hidden>打开报告修正</button></div><p data-analysis-status role="status"></p><p data-summary></p><ol data-steps></ol><details data-evidence hidden><summary>查看依据与原始日志</summary><ul></ul></details><p data-diagnosis-error role="alert" hidden></p></section></div>';
  const live=panel.querySelector('[data-live]'),diagnosis=panel.querySelector('[data-diagnosis]'),failure=panel.querySelector('[data-failure]');
  const guide=document.createElement('ol');guide.setAttribute('aria-label','停止后的处理步骤');
  for(const text of ['核对当前停止原因及原始日志。','失败任务点击“生成 AI 建议”，核对责任方和续接条件。','按建议选择配置、报告修正、等待恢复或单次实施授权，并完成要求的验证。','条件满足后点击“运行任务”或“恢复任务”，核对新的执行结果。']){const item=document.createElement('li');item.textContent=text;guide.append(item);}
  live.after(guide);
  const toggle=diagnosis.querySelector('input'),analyze=panel.querySelector('[data-analyze]'),correct=panel.querySelector('[data-correct]');
  const reason=panel.querySelector('[data-reason]'),status=panel.querySelector('[data-analysis-status]'),summary=panel.querySelector('[data-summary]');
  const steps=panel.querySelector('[data-steps]'),error=panel.querySelector('[data-diagnosis-error]');
  const options=document.createElement('div');options.className='recovery-options';steps.after(options);
  let recoveryRevision=null;
  async function choose(option,button){
    button.disabled=true;error.hidden=true;
    try{
      const settings={open_execution_settings:'runtime',open_roles:'roles',open_resources:'runtime'};
      if(settings[option.action])panel.dispatchEvent(new CustomEvent('open-recovery-setting',{detail:settings[option.action]}));
      else if(option.action==='view_evidence'){evidence.hidden=false;evidence.open=true;}
      else if(option.action==='resume_wait'){if(!recoveryRevision)throw new Error('请重新生成恢复建议');await transport.taskOperation(task.id,'resume-wait',{recovery_revision:recoveryRevision});status.textContent='等待条件已确认，请点击运行任务续接';}
      else if(option.action==='keep_waiting')status.textContent='保留当前检查点，完成环境准备后再续接';
      else if(option.action==='grant_attempt'){
        options.querySelector('[data-grant-form]')?.remove();
        const snapshot=await transport.taskOperation(task.id,'recovery-status',{});
        if(!snapshot.can_grant)throw new Error('当前派单不满足单次续接条件，或已有待用授权');
        if(snapshot.revision!==recoveryRevision)throw new Error('恢复状态已变化，请重新生成建议');
        const form=document.createElement('form'),label=document.createElement('label'),input=document.createElement('textarea'),submit=document.createElement('button');
        form.dataset.grantForm='';
        label.textContent='环境变化和本次续接原因';input.required=true;label.append(input);submit.type='submit';submit.textContent='授权一次实施';
        form.append(label,submit);button.after(form);
        const payload={id:crypto.randomUUID(),revision:snapshot.revision};
        form.addEventListener('submit',async event=>{
          event.preventDefault();submit.disabled=true;
          try{await transport.taskOperation(task.id,'grant-attempt',{...payload,reason:input.value});form.remove();status.textContent='已授权一次 Worker 实施，请点击运行任务。历史次数、裁决和累计预算保留';}
          catch(problem){error.textContent=problem.message||String(problem);error.hidden=false;}
          finally{submit.disabled=false;}
        });
      }else throw new Error('恢复动作无效，请重新生成建议');
    }catch(problem){error.textContent=problem.message||String(problem);error.hidden=false;}
    finally{button.disabled=false;}
  }
  const evidence=panel.querySelector('[data-evidence]'),sources=evidence.querySelector('ul'),settingError=panel.querySelector('[data-setting-error]');
  for(const node of [reason,summary,steps,error,sources,settingError])node.dataset.userContent='';
  const agent=task.kind==='agent';diagnosis.hidden=!agent;
  const schedule=supervisionPanel(transport,task.id,value=>{if(!saving){toggle.checked=value.auto_diagnosis===true;toggle.disabled=false;}});
  panel.append(schedule);if(followup)panel.append(followup);
  let current=task,configLoaded=false,saving=false,loading=false,lastRead=0;
  let failureKey='',viewKey='',analyzing=false;
  const names={Pending:'待运行',Running:'运行中',Pausing:'暂停中',Paused:'已暂停',Stopping:'停止中',Stopped:'已停止',Interrupted:'运行中断',Succeeded:'已完成',Failed:'失败'};
  const items=values=>values.map(text=>{const item=document.createElement('li');item.textContent=text;return item;});
  function render(result){
    const key=JSON.stringify(result);if(viewKey===key)return;viewKey=key;
    analyzing=result.status==='analyzing';
    recoveryRevision=result.recovery?.revision||null;
    analyze.disabled=analyzing||result.status==='unavailable';
    analyze.textContent=['failed','ready'].includes(result.status)?'重新生成 AI 建议':'生成 AI 建议';
    correct.hidden=true;
    status.textContent=analyzing?'Referee 正在诊断':result.status==='ready'?'Referee 修正建议':'';
    summary.textContent=result.summary||'';
    steps.replaceChildren(...items(result.steps||[]));
    options.replaceChildren();
    const choices=result.needs_referee?[{label:'配置 Referee',action:'open_roles',owner:'环境管理方',stage:'角色配置',instructions:'配置 Referee 后重新生成恢复建议',verification:'角色配置保存成功',resume_condition:'生成恢复建议'}]:result.recovery_options?.options||[];
    for(const option of choices){
      const section=document.createElement('section'),heading=document.createElement('h4'),body=document.createElement('p'),check=document.createElement('p'),button=document.createElement('button');
      heading.textContent=option.label;body.textContent=[option.owner,option.stage,option.instructions].join(' · ');
      check.textContent=`验证要求 ${option.verification}。续接条件 ${option.resume_condition}`;
      button.type='button';button.textContent=option.label;button.addEventListener('click',()=>void choose(option,button));
      section.append(heading,body,check,button);options.append(section);
    }
    const refs=[...(result.evidence||[]),result.logs].filter(Boolean);
    evidence.hidden=!refs.length;sources.replaceChildren(...items(refs));
    error.hidden=!result.error;error.textContent=result.error||'';
  }
  async function read(action='get'){
    if(loading||!failureKey)return;
    const key=failureKey;loading=true;lastRead=Date.now();
    try{const result=await transport.taskOperation(task.id,'monitor-diagnosis',{action});if(key===failureKey)render(result);}
    catch(problem){if(key===failureKey)render({status:'failed',error:problem.message||String(problem)});}
    finally{loading=false;}
  }
  async function preference(payload){
    saving=true;toggle.disabled=true;settingError.hidden=true;
    try{const result=await transport.taskOperation(task.id,'supervision',payload);toggle.checked=result.auto_diagnosis===true;configLoaded=true;}
    catch(problem){if(payload.action==='diagnosis')toggle.checked=!payload.enabled;settingError.textContent=problem.message||String(problem);settingError.hidden=false;}
    finally{saving=false;toggle.disabled=!configLoaded;void read();}
  }
  toggle.addEventListener('change',()=>void preference({action:'diagnosis',enabled:toggle.checked}));
  analyze.addEventListener('click',()=>void read('analyze'));
  correct.addEventListener('click',()=>panel.dispatchEvent(new Event('open-report-correction')));
  panel.addEventListener('toggle',()=>{if(panel.open){if(agent&&!configLoaded&&!saving)void preference({});void read();}});
  panel.update=updated=>{
    current=updated;followup?.update(current);
    const stage=current.workflow?.design_requirement||current.workflow?.assignment?.id||current.workflow?.phase;
    const label=[names[current.status]||current.status,stage].filter(Boolean).join(' · ');
    if(live.textContent!==label)live.textContent=label;
    const failed=current.status==='Failed';failure.hidden=!failed;
    guide.hidden=!['Failed','Interrupted','Stopped'].includes(current.status);
    const original=current.workflow?.error||current.workflow_error||current.modules?.find(module=>module.status==='Failed')?.detail||'';
    guide.firstElementChild.textContent=original?`核对停止原因：${original}。查看原始日志。`:'核对当前停止原因及原始日志。';
    if(reason.textContent!==original)reason.textContent=original;
    if(!agent){analyze.hidden=true;return;}
    const key=failed?JSON.stringify([current.workflow?.calls,stage,original]):'';
    if(key!==failureKey){failureKey=key;lastRead=0;render({status:'unavailable'});}
    if(panel.open&&!panel.hidden&&key&&Date.now()-lastRead>=2000)void read();
  };
  panel.showCreationFailure=message=>schedule.showCreationFailure(message);
  panel.isAnalyzing=()=>panel.open&&!panel.hidden&&analyzing;
  panel.update(task);
  return panel;
}
export function supervisionCreation(form){
  const root=form.querySelector("#supervision-create"),toggle=document.createElement("input"),label=document.createElement("label"),group=document.createElement("div");
  toggle.type="checkbox";toggle.name="enable-supervision";label.append(toggle,document.createTextNode("启用任务巡检"));fields(group,true);root.append(label,group);
  const update=()=>{for(const input of group.querySelectorAll("input"))input.disabled=!toggle.checked;};toggle.addEventListener("change",update);
  return {reset:update,input(){if(!toggle.checked)return null;return Object.fromEntries([...group.querySelectorAll("input")].map(input=>[input.name,input.value]));}};
}

export function recoveryFollowupPanel(task, transport, refreshTasks) {
  const panel = document.createElement("details");
  panel.className = "supervision-panel recovery-followup";
  panel.innerHTML = `<summary>本地配置自动恢复</summary>
    <p>等待目标配置时，从主项目根目录的已提交模板生成文件。目标须被 Git 忽略。</p>
    <form>
      <label>模板文件<input name="template" placeholder="runner.example.json" required maxlength="128"></label>
      <label>目标配置<input name="target" placeholder="runner.local.json" required maxlength="128"></label>
      <div class="form-actions"><button type="submit">保存并启用</button><button type="button" data-disable>关闭自动修复</button></div>
    </form>
    <p role="status"></p><p data-intervention aria-live="polite" hidden></p><p data-blocker hidden></p><p role="alert" hidden></p>`;
  const form = panel.querySelector("form");
  const status = panel.querySelector('[role="status"]');
  const error = panel.querySelector('[role="alert"]');
  const intervention = panel.querySelector("[data-intervention]");
  const blocker = panel.querySelector("[data-blocker]");
  const disable = form.querySelector("[data-disable]");
  let current = task.workflow?.recovery_followup;
  let dirty = false;
  let busy = false;

  function render() {
    status.textContent = current?.enabled ? "本地配置自动恢复已启用" : "本地配置自动恢复已关闭";
    disable.hidden = !current?.enabled;
    if (!dirty) {
      form.elements.namedItem("template").value = current?.rule?.template || "";
      form.elements.namedItem("target").value = current?.rule?.target || "";
    }
    const last = current?.last_intervention;
    intervention.hidden = !last;
    blocker.hidden = !last?.condition;
    if (last) {
      const labels = {applying: "正在恢复配置", restored: "配置已补齐", failed: "配置恢复失败"};
      intervention.textContent = `${labels[last.status]} · ${last.target} · ${new Date(last.at).toLocaleString()}${last.error ? ` · ${last.error}` : ""}`;
      blocker.textContent = last.condition;
    }
  }

  async function change(payload) {
    if (busy) return;
    busy = true;
    form.setAttribute("aria-busy", "true");
    for (const control of form.elements) control.disabled = true;
    error.hidden = true;
    try {
      current = await transport.taskOperation(task.id, "recovery-followup", payload);
      dirty = false;
      render();
      await refreshTasks();
    } catch (reason) {
      error.textContent = reason.message || String(reason);
      error.hidden = false;
    } finally {
      form.removeAttribute("aria-busy");
      for (const control of form.elements) control.disabled = false;
      busy = false;
    }
  }

  form.addEventListener("input", () => { dirty = true; });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void change({action: "save", ...Object.fromEntries(new FormData(form))});
  });
  disable.addEventListener("click", () => void change({action: "disable"}));
  panel.update = (updated) => {
    current = updated.workflow?.recovery_followup;
    if (current?.error) {
      error.textContent = current.error;
      error.hidden = false;
    }
    render();
  };
  panel.update(task);
  return panel;
}

export function taskChatWorkspace(page, chat, trigger) {
  const layout = document.createElement('div');
  layout.className = 'task-chat-workspace';
  const work = document.createElement('div');
  work.className = 'task-work-area';
  const editor = document.createElement('section');
  editor.className = 'task-recovery-editor'; editor.hidden = true;
  editor.setAttribute('aria-label', '任务修正');
  work.append(editor);
  for (const node of page.querySelectorAll(':scope > .workspace-content')) work.append(node);
  const historyArea = document.createElement('section');
  historyArea.className = 'task-chat-history-area'; historyArea.setAttribute('aria-label','AI 对话记录');
  historyArea.append(chat.history);
  const sessionManager = document.createElement('section'); sessionManager.className = 'chat-session-manager';
  sessionManager.setAttribute('aria-label', '会话管理'); sessionManager.setAttribute('popover', 'auto');
  sessionManager.append(chat.history.querySelector('.chat-sessions'), chat.history.querySelector('.chat-session-confirmation'));
  const closeManager = sessionManager.querySelector('[data-close]'); closeManager.textContent = '关闭会话管理';
  closeManager.addEventListener('click', () => sessionManager.hidePopover());
  chat.append(sessionManager);
  chat.openSessions = () => sessionManager.showPopover();
  for (const node of chat.querySelectorAll(':scope > .form-actions')) historyArea.append(node);
  const feed = work.querySelector('.execution-conclusion-pane');
  feed.append(historyArea);
  chat.messageArea = historyArea; chat.workspaceHistory = feed.closest('.execution-feed');
  chat.history.querySelector('[data-reason]').hidden = true;
  chat.history.querySelector('[data-status]').classList.add('visually-hidden');
  const composer = page.querySelector(':scope > .workspace-composer');
  const requirementForm = composer.querySelector('form'), chatForm = chat.querySelector('[data-chat-form]');
  composer.querySelector('header h2').remove();
  requirementForm.hidden = true;
  composer.setAttribute('aria-label', 'AI 输入');
  composer.classList.add('shared-task-input'); composer.append(chatForm); chat.append(composer);
  composer.syncInput = expanded => { requirementForm.hidden = true; chatForm.hidden = expanded === false; };
  composer.addEventListener('focus-requirement', () => { chat.openChat(); });
  composer.addEventListener('keydown', event => {
    if (event.target.tagName !== 'TEXTAREA' || event.key !== 'Enter' || event.shiftKey || event.ctrlKey || event.metaKey || event.altKey || event.isComposing || event.keyCode === 229 || event.defaultPrevented) return;
    event.preventDefault();
    const form = event.target.form, submit = [...form.querySelectorAll('button[type=submit]')].find(button => button.getClientRects().length);
    if (submit && !submit.disabled) form.requestSubmit(submit);
  });
  layout.append(work, chat); page.append(layout); page.classList.add('has-task-chat');
  let active = false;
  chat.openChat = () => {
    page.dispatchEvent(new Event('show-task-activity'));
    composer.dataset.deliveryExpanded = 'true'; composer.syncInput(true);
    trigger.setAttribute('aria-expanded', 'true');
    if (active) chatForm.querySelector('textarea').focus();
  };
  chat.closeChat = () => { trigger.focus(); };
  layout.setVisible = value => { active = value; chat.setVisible(active); };
  layout.editor = editor;
  layout.showEditor = () => { editor.hidden = !editor.querySelector('dialog[open]'); editor.scrollIntoView({block:'nearest'}); };
  trigger.setAttribute('aria-expanded', 'false');
  return layout;
}

export function taskChatDialog(task, transport, correct, replan) {
  const dialog = document.createElement('aside');
  dialog.className = 'task-chat-panel';
  dialog.setAttribute('aria-label', '任务 AI 对话');
  dialog.innerHTML = '<section class="chat-history"><div class=chat-sessions><label>会话<select aria-label=会话></select></label><button type=button data-new>新建会话</button><button type=button data-delete>删除会话</button><button type=button data-clear>清理历史</button><button type=button data-refresh>刷新对话</button><button type=button data-close>收起对话</button></div><p data-compression role=status></p><div data-messages role="log" aria-label="对话记录"></div></section><p data-reason></p><p data-status role="status"></p><p data-error role="alert" hidden></p><div class="form-actions"><button type="button" data-cancel hidden>取消分析</button></div><form data-chat-form><label>询问 AI<textarea name="question" rows="3" required placeholder="输入需求、项目管理指令或问题"></textarea></label><button type="submit">发送</button></form>';
  const history = dialog.querySelector('.chat-history');
  dialog.history = history;
  const get = selector => dialog.querySelector(selector) || history.querySelector(selector) || dialog.messageArea?.querySelector(selector);
  const form = get('[data-chat-form]'), input = form.querySelector('textarea'), error = get('[data-error]');
  const options = document.createElement('div'); options.className = 'chat-execution-options';
  const modelLabel = document.createElement('label'), model = document.createElement('input'), models = document.createElement('datalist');
  modelLabel.textContent = '模型'; model.name = 'model'; model.placeholder = '沿用 Reviewer';
  models.id = 'chat-models-' + task.id; model.setAttribute('list', models.id); modelLabel.append(model, models);
  const effortLabel = document.createElement('label'), effort = document.createElement('select');
  effortLabel.textContent = '推理强度'; effort.name = 'reasoning_effort'; effortLabel.append(effort);
  const toolbar = document.createElement('div'); toolbar.className = 'chat-composer-toolbar';
  const actions = document.createElement('div'); actions.className = 'chat-composer-actions';
  const send = form.querySelector('button[type="submit"]');get('[data-cancel]').remove();
  send.className = 'chat-send'; send.setAttribute('aria-label', '发送'); send.title = '发送（Enter）';
  send.innerHTML = '<span aria-hidden="true">↑</span>';
  input.placeholder = '发送消息，提出需求或处理项目问题';
  options.append(modelLabel, effortLabel);
  actions.append(send); toolbar.append(options, actions); form.append(toolbar);
  const preferenceKey = 'auto-monitor.chat-options.' + task.id;
  let catalog = [], savedOptions = {};
  try { savedOptions = JSON.parse(localStorage.getItem(preferenceKey) || '{}') || {}; } catch {}
  model.value = savedOptions.model || '';
  const updateEfforts = () => {
    const selected = effort.value || savedOptions.reasoning_effort || '';
    const supported = catalog.find(row => row.id === model.value)?.supported_reasoning_efforts;
    const values = Array.isArray(supported) ? supported : ['low','medium','high','xhigh','max'];
    effort.replaceChildren();
    for (const value of ['', ...values]) { const option = document.createElement('option'); option.value = value; option.textContent = value || '沿用 Reviewer'; effort.append(option); }
    effort.value = values.includes(selected) ? selected : '';
  };
  updateEfforts();
  const saveOptions = () => {
    savedOptions = {model:model.value, reasoning_effort:effort.value};
    try { localStorage.setItem(preferenceKey, JSON.stringify(savedOptions)); } catch {}
    pending = null;
  };
  model.addEventListener('input', () => { updateEfforts(); saveOptions(); });
  effort.addEventListener('change', saveOptions);
  let configurationLoaded = false;
  async function loadConfiguration() {
    if (configurationLoaded) return;
    const [detail, config] = await Promise.all([transport.taskOperation(task.id, 'detail'), transport.serviceOperation('config')]);
    const role = detail.workflow.config.reviewer;
    const connection = role.connection_mode === 'cli' && config.agent_catalog?.connections?.[role.provider]?.api_configured ? config.agent_catalog?.cli_models : config.agent_catalog?.models;
    catalog = role.provider === 'paseo' ? config.agent_catalog?.paseo_backends?.find(row => row.id === role.backend)?.models || [] : connection?.[role.provider]?.models || [];
    models.replaceChildren(...catalog.map(row => { const option = document.createElement('option'); option.value = row.id; option.label = row.label || row.id; return option; }));
    model.placeholder = role.model || '沿用 Reviewer'; updateEfforts(); configurationLoaded = true;
  }
  let current = task, revision = '', busy = false, pending = null, timer = null, loading = false;
  let visible = false, transcriptKey = '', stateKey = '', failureKey = '', scrollPosition = 0, session = '', readOnly = false, canContinue = false, currentRevision = '';
  const drafts = new Map(), messageNodes = new Map();
  let lastView = null, reading = false, sessionsKey = '', stopError = false;
  const confirmation = document.createElement('section');
  confirmation.className = 'chat-session-confirmation';
  confirmation.setAttribute('aria-label', '确认会话操作');
  confirmation.hidden = true;
  const confirmationText = document.createElement('p'), approve = document.createElement('button'), cancel = document.createElement('button');
  approve.type = cancel.type = 'button';
  cancel.textContent = '取消';
  confirmation.append(confirmationText, approve, cancel);
  history.querySelector('.chat-sessions').after(confirmation);
  let confirmationState = null;
  for (const selector of ['[data-reason]','[data-status]','[data-error]']) history.append(get(selector));
  const operation = payload => transport.taskOperation(task.id, 'task-chat', {session, ...payload});
  const available = () => (!readOnly || canContinue) && current.kind === 'agent';
  function controls() {
    if (loading || busy || !available() || confirmationState?.session !== session || confirmationState?.revision !== currentRevision) {
      confirmationState = null; confirmation.hidden = true;
    }
    const hasText=Boolean(input.value.trim()), running=['Running','Pausing','Stopping'].includes(current.status);
    const stopping=(busy||running)&&!hasText, label=stopping?(busy?'停止回复':'停止任务'):'发送';
    send.disabled=stopping?loading:loading||!revision||!available()||!hasText;
    send.type=stopping?'button':'submit';send.className=stopping?'chat-stop':'chat-send';
    send.setAttribute('aria-label',label);send.title=stopping?label:'发送（Enter）';
    const icon=stopping?'■':'↑';if(send.firstChild.textContent!==icon)send.firstChild.textContent=icon;

    for (const name of ['new','delete','clear']) get('[data-'+name+']').disabled = busy || loading || current.kind !== 'agent';
    model.disabled = effort.disabled = loading || busy;
    get('.chat-sessions select').disabled = loading || busy;
  }
  function showError(reason) { error.textContent = reason.message || String(reason); error.hidden = false; }
  function render(value, optimistic = false) {
    if (!optimistic) lastView = value;
    revision = value.revision; currentRevision = value.current_revision || revision; busy = value.busy; readOnly = value.read_only === true; canContinue = value.can_continue === true;
    const selected = value.session || '';
    if (selected !== session) {
      drafts.set(session, {text:input.value,scroll:dialog.workspaceHistory.scrollTop});
      const draft = drafts.get(selected); input.value = draft?.text ?? (session ? '' : input.value); scrollPosition = draft?.scroll || 0;
    }
    session = selected;
    const select = get('.chat-sessions select'), nextSessions = JSON.stringify([session, value.sessions]);
    if (sessionsKey !== nextSessions) {
      sessionsKey = nextSessions; select.replaceChildren();
      for (const row of value.sessions || []) {
        const option = document.createElement('option'); option.value = row.id;
        option.textContent = row.title + (row.created_at ? ' · ' + new Date(row.created_at*1000).toLocaleString() : '') + ' · ' + row.id.slice(-8);
        select.append(option);
      }
      if (!select.querySelector('option[value="'+CSS.escape(session)+'"]')) { const option = document.createElement('option'); option.value = session; option.textContent = '当前会话'; select.append(option); }
      select.value = session;
    }
    get('[data-compression]').textContent = value.compression?.summary ? '上下文已自动压缩，原始消息保留' : '';
    get('[data-reason]').textContent = value.reason || '';
    if (value.queue_error) showError(value.queue_error);

    get('[data-status]').textContent = busy ? 'AI 正在处理，可继续发送' : available() ? '可继续提问' : '历史会话仅供查看，请新建会话';
    const transcript = get('[data-messages]'), scroll = dialog.workspaceHistory;
    const position = scroll.scrollTop, follow = scroll.scrollHeight - scroll.clientHeight - position < 40;
    if (scrollPosition > 0) scroll.closest('.execution-feed')?.querySelector('.log-tail-follow[aria-label="执行记录：跟随最新"][aria-pressed="true"]')?.click();
    if (transcriptKey !== session) { transcriptKey = session; transcript.replaceChildren(); messageNodes.clear(); }
    const ids = new Set();
    let changed = false;
    for (const row of value.messages || []) {
      ids.add(row.id);
      let node = messageNodes.get(row.id);
      if (!node) {
        const message = document.createElement('article'); message.dataset.messageId = row.id;
        message.innerHTML = '<p class="chat-question"></p><p class="chat-answer" aria-label="助手回复"></p><ol></ol><section class="chat-tools" aria-label="执行步骤"><div role="list"></div></section><div class="chat-activity" role="status" aria-label="AI 正在生成"><span class="chat-activity-dots" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i><i></i></span><time></time></div><p class="chat-message-error" role="alert"></p><button type="button" hidden></button>';
        node = {message, key:'', question:message.querySelector('.chat-question'), answer:message.querySelector('.chat-answer'), steps:message.querySelector('ol'), tools:message.querySelector('.chat-tools [role=list]'), toolNodes:new Map(), activity:message.querySelector('.chat-activity'), failure:message.querySelector('.chat-message-error'), retry:message.querySelector('button')};
        node.retry.addEventListener('click', () => { dialog.openChat(); input.value = node.question.textContent; pending = null; controls(); input.focus(); });
        messageNodes.set(row.id, node); transcript.append(message);
      }
      const key = JSON.stringify(row);
      if (node.key === key) continue;
      node.key = key; changed = true;
      node.question.textContent = row.text;
      const overflow = /上下文超限|input_too_large|Input exceeds the maximum length/.test(row.error || '');
      const live = row.live_output || '', summary = row.summary || '';
      const messageError = row.error === 'task_id, candidate_id, or input_revision does not match' ? '对话报告绑定不匹配。请重试并按本轮 report_template 修正 task_id、candidate_id 和 input_revision，故障证据中的派单绑定仅供分析。原始错误：' + row.error : row.error;
      const body = live && summary && !live.includes(summary) ? live + '\n\n' + summary : live || summary;
      const text = overflow ? '上下文超限，完整证据已保留。请压缩上下文后重试，或新建会话发送当前问题。' : body || (row.status === 'queued' ? '排队中' : row.status === 'analyzing' ? '' : messageError || '分析未完成');
      const previous = node.answer.textContent;
      if (text !== previous) {
        if (previous && text.startsWith(previous)) node.answer.firstChild.appendData(text.slice(previous.length));
        else node.answer.textContent = text;
      }
      node.answer.hidden = !text;
      const stepsKey = JSON.stringify(row.steps || []);
      if (node.stepsKey !== stepsKey) {
        node.stepsKey = stepsKey; node.steps.replaceChildren();
        for (const text of row.steps || []) { const item = document.createElement('li'); item.textContent = text; node.steps.append(item); }
      }
      const toolStatuses = {in_progress:'执行中',completed:'成功',failed:'失败',interrupted:'中断',unknown:'状态未知'};
      for (const step of row.activities || []) {
        let tool = node.toolNodes.get(step.id);
        if (!tool) {
          const item = document.createElement('div'), time = document.createElement('time');
          item.className = 'execution-event execution-command'; item.setAttribute('role','listitem');
          const detail = document.createElement('details'), title = document.createElement('summary'), command = document.createElement('pre'), output = document.createElement('pre');
          command.setAttribute('aria-label','命令或操作'); output.setAttribute('aria-label','执行输出');
          command.tabIndex = output.tabIndex = 0;
          detail.append(title,command,output); item.append(time,detail); node.tools.append(item);
          tool = {item,time,detail,title,command,output}; node.toolNodes.set(step.id,tool);
        }
        tool.item.dataset.toolStatus = step.status;
        const date = new Date(typeof row.created_at === 'number' && Number.isFinite(row.created_at) ? row.created_at*1000 : NaN);
        const validTime = Number.isFinite(date.getTime());
        const timestamp = validTime ? date.toLocaleString(document.documentElement.lang,{year:'numeric',month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',second:'2-digit',hourCycle:'h23'}) : '时间未知';
        if (validTime) tool.time.dateTime = date.toISOString();
        else tool.time.removeAttribute('datetime');
        if (tool.time.textContent !== timestamp) tool.time.textContent = timestamp;
        tool.time.title = validTime ? '对话开始时间' : '对话开始时间未知';
        tool.time.setAttribute('aria-label',tool.time.title+'：'+timestamp);
        const command = step.command || '', firstLine = command.split('\n')[0];
        const preview = (toolStatuses[step.status] || '状态未知')+' · '+step.tool+(command?' · '+firstLine.slice(0,160)+(firstLine.length>160||command.includes('\n')?'…':''):'');
        if (tool.title.textContent !== preview) tool.title.textContent = preview;
        const output = (step.output || '')+(step.exit_code == null ? '' : '\n退出码：'+step.exit_code);
        const commandTop = tool.command.scrollTop, outputTop = tool.output.scrollTop;
        if (tool.command.textContent !== command) { tool.command.textContent = command; tool.command.scrollTop = commandTop; }
        if (tool.output.textContent !== output) { tool.output.textContent = output; tool.output.scrollTop = outputTop; }
        tool.command.hidden = !command; tool.output.hidden = !output;
      }
      node.activity.hidden = row.status !== 'analyzing';
      node.activity.dataset.startedAt = row.created_at || Math.floor(Date.now()/1000);
      node.failure.hidden = !(row.status === 'failed' && (body || overflow) && row.error);
      node.failure.textContent = node.failure.hidden ? '' : messageError;
      node.retry.hidden = row.status !== 'failed'; node.retry.disabled = !available();
      node.retry.textContent = overflow ? '压缩上下文后重试' : '重试此问题';
    }
    for (const [id, node] of messageNodes) {
      if (!ids.has(id)) { node.message.remove(); messageNodes.delete(id); changed = true; }
    }
    if (changed) scroll.scrollTop = follow ? scroll.scrollHeight : position;
    if (scrollPosition) {
      const restore = scrollPosition; scrollPosition = 0;
      scroll.scrollTop = restore;
      requestAnimationFrame(() => { scroll.scrollTop = restore; scroll.dispatchEvent(new Event('scroll')); });
    }
    for (const activity of transcript.querySelectorAll('.chat-activity:not([hidden])')) {
      const time = activity.querySelector('time'), elapsed = Math.max(0, Math.floor(Date.now()/1000 - Number(activity.dataset.startedAt))) + 's';
      if (time.textContent !== elapsed) time.textContent = elapsed;
    }
    controls();
  }
  async function refresh(force = false) {
    clearTimeout(timer);
    if ((!visible && !force) || !dialog.isConnected || loading || reading) return;
    reading = true;
    const requestedState = stateKey, requestedSession = session, requestedView = lastView;
    try { await loadConfiguration(); const value = await operation({action:'get'}); if (!loading && requestedState === stateKey && requestedSession === session && requestedView === lastView) { render(value); if (!stopError) error.hidden = !value.queue_error; } }
    catch (reason) { showError(reason); }
    finally { reading = false; if (visible && (busy || requestedState !== stateKey || requestedSession !== session)) timer = setTimeout(refresh, 250); }
  }
  form.addEventListener('submit', async event => {
    event.preventDefault();
    if (loading || !available()) return;
    const text = input.value;
    if (!text.trim()) return;
    dialog.openChat();
    if (!pending || pending.text !== text || pending.revision !== currentRevision) pending = {action:'send', id:crypto.randomUUID(), revision:currentRevision, session, text, execution_options:{model:model.value, reasoning_effort:effort.value}};
    clearTimeout(timer); loading = true; stopError = false; error.hidden = true;
    render({...lastView, busy:true, messages:[...(lastView?.messages || []), {...pending, status:busy?'queued':'analyzing', created_at:Math.floor(Date.now()/1000)}]}, true);
    try { render(await operation(pending)); if (input.value === text) input.value = ''; pending = null; }
    catch (reason) { render(lastView); showError(reason); }
    finally { loading = false; controls(); if (visible && busy) timer = setTimeout(refresh, 250); }
  });
  get('.chat-sessions select').addEventListener('change', () => {
    drafts.set(session, {text:input.value,scroll:dialog.workspaceHistory.scrollTop});
    session = get('.chat-sessions select').value; pending = null; transcriptKey = '';
    const draft = drafts.get(session); input.value = draft?.text || ''; scrollPosition = draft?.scroll || 0;controls();
    void refresh(true);
  });
  async function manage(action, confirmed = false) {
    if (loading || busy) return;
    if (action !== 'create' && !confirmed) {
      confirmationState = {action, session, revision:currentRevision};
      confirmationText.textContent = action === 'clear' ? '清理此任务的全部历史会话？' : '删除当前会话？';
      approve.textContent = action === 'clear' ? '确认清理历史' : '确认删除会话';
      confirmation.hidden = false; cancel.focus(); return;
    }
    loading = true; controls();
    try {
      const value = await operation({action, revision:currentRevision, id:crypto.randomUUID()});
      if (action === 'create') drafts.set(session, {text:input.value,scroll:dialog.workspaceHistory.scrollTop});
      else if (action === 'clear') drafts.clear();
      else drafts.delete(session);
      if (action !== 'create') input.value = ''; pending = null; transcriptKey = ''; render(value);
    } catch (reason) { showError(reason); }
    finally { loading = false; controls(); }
  }
  approve.addEventListener('click', () => {
    const selected = confirmationState;
    confirmationState = null; confirmation.hidden = true;
    if (selected && selected.session === session && selected.revision === currentRevision) void manage(selected.action, true);
  });
  cancel.addEventListener('click', () => {
    const selected = confirmationState; confirmationState = null; confirmation.hidden = true;
    get(selected?.action === 'clear' ? '[data-clear]' : '[data-delete]').focus();
  });
  get('[data-new]').addEventListener('click', () => void manage('create'));
  get('[data-delete]').addEventListener('click', () => void manage('delete'));
  get('[data-clear]').addEventListener('click', () => void manage('clear'));
  get('[data-refresh]').addEventListener('click', () => void refresh(true));
  input.addEventListener('input',controls);
  send.addEventListener('click',async()=>{
    if(send.type!=='button'||loading)return;
    const cancelReply=busy;loading=true;stopError=false;error.hidden=true;controls();
    try{if(cancelReply)await operation({action:'cancel'});else await transport.taskOperation(task.id,'stop',{});}
    catch(reason){stopError=true;showError(reason);}
    finally{loading=false;controls();void refresh(true);}
  });
  dialog.setVisible = value => {
    if (visible === value) return;
    const transcript = dialog.workspaceHistory;
    if (visible) scrollPosition = transcript.scrollTop;
    visible = value; clearTimeout(timer);
    if (value) {
      if (scrollPosition > 0) transcript.closest('.execution-feed')?.querySelector('.log-tail-follow[aria-label="执行记录：跟随最新"][aria-pressed="true"]')?.click();
      requestAnimationFrame(() => { transcript.scrollTop = scrollPosition; }); void refresh();
    }
  };
  dialog.update = value => {
    current = value; controls();
    const next = JSON.stringify([value.status, value.workflow?.calls, value.workflow?.error]);
    if (next === stateKey) return;
    stateKey = next;
    const fault = ['Failed','Interrupted'].includes(value.status) ? JSON.stringify([value.status, value.workflow?.error]) : '';
    failureKey = fault;
    if (visible) void refresh();
  };
  return dialog;
}
