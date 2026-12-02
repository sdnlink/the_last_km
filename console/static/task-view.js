import {i18n,i18nHTML} from './i18n.js';
import {$,$$,escape,duration,active,dateTimeLabel,recordTime,newestFirst,stableHTML,roleName,rolePresentation,stateLabel,taskMotion,taskNarrative} from './ui.js';
import {paginate,pagedList,resetPage} from './pagination.js';
function fullLogURL(id,file){
 return `/api/tasks/${encodeURIComponent(id)}/logs?file=${encodeURIComponent(file)}&full=1`;
}
function failureReasonHTML(task){
 const {raw_summary,reason_files}=task.failure;
 const files=new Set(task.id?reason_files:[]);
 return raw_summary.split(/([A-Za-z0-9_.-]+)/).map(text=>files.has(text)?
   `<a href="${escape(fullLogURL(task.id,text))}" target="_blank" rel="noopener">${escape(text)}</a>`:escape(text)).join('');
}
function requirementReviewHTML(brief){
 if(!brief?.status)return '';
 const status=({ready:i18n('已就绪'),reviewing:i18n('独立审查中'),failed:i18n('执行失败'),needs_input:i18n('需要补充信息')})[brief.status]||brief.status;
 const fields=[[i18n('验收条件'),'acceptance_criteria'],[i18n('约束'),'constraints'],[i18n('假设'),'assumptions'],[i18n('阻塞条件'),'blockers']];
 return i18nHTML`<h3>reviewer 需求完善 · ${escape(status)}</h3><div class="requirement-text">${escape(brief.summary)}</div><p>${recordTime(brief.at)}</p>${brief.refined_requirement?`<div class="requirement-text">${escape(brief.refined_requirement)}</div>`:''}${fields.filter(([,key])=>brief[key]?.length).map(([label,key])=>`<h4>${label}</h4>${pagedList('review-'+key,brief[key],c=>`<li>${escape(c)}</li>`)}`).join('')}<p>原始需求保留；这些补充不代表功能已经实现。</p>`;
}
function failureHTML(task){
 const f=task.failure;if(!f)return '';
 const changes=f.workspace_changes;
 const changedHTML=changes?i18nHTML`<details open data-key="requirement-workspace-changes"><summary>审查期间变化文件 · ${escape(changes.count)} 项</summary><ul>${(changes.files||[]).map(item=>`<li>${escape(({added:i18n('新增'),removed:i18n('删除'),modified:i18n('修改')})[item.change]||item.change)} · ${escape(item.file)}</li>`).join('')}</ul>${changes.report_file?i18nHTML`<a href="${escape(fullLogURL(task.id,changes.report_file))}" target="_blank" rel="noopener">查看完整变化记录</a>`:''}</details>`:'';
 const reviewHTML=f.review_output_file?i18nHTML`<p><a href="${escape(fullLogURL(task.id,f.review_output_file))}" target="_blank" rel="noopener">查看 reviewer 完整原始结果（未获 watcher 接受）</a></p>`:'';
 return i18nHTML`<section class="detail-alert task-failure" role="status"><h3>${escape(f.title)}</h3><p>${escape(f.reason)}</p><p>停止阶段：${escape(f.phase)}${f.round!=null?' · '+i18n`第 ${escape(f.round)} 轮`:''} · ${escape(f.role||'watcher')}${f.exit_code!=null?i18n(' · 监督进程退出码 ')+escape(f.exit_code):''}</p>${f.expected_commit?i18nHTML`<p>任务绑定版本：<code>${escape(f.expected_commit)}</code></p>`:''}${f.actions?.length?i18nHTML`<strong>处理建议</strong><ul>${f.actions.map(a=>`<li>${escape(a)}</li>`).join('')}</ul>`:''}${changedHTML}${reviewHTML}${f.raw_summary?i18nHTML`<details open data-key="failure-raw"><summary>原始停止原因 · ${escape(f.source||i18n('运行记录'))}</summary><pre>${failureReasonHTML(task)}</pre></details>`:''}${f.recent_failures?.length?i18nHTML`<details data-key="failure-history"><summary>此前中断记录（不等同于本次最终原因）</summary><ul>${f.recent_failures.slice().reverse().map(r=>i18nHTML`<li>第 ${escape(r.round)} 轮 ${escape(r.role)}：${escape(r.reason)}</li>`).join('')}</ul></details>`:''}<p>${task.pipeline_mode==='protocol'?i18n('Reviewer 负责交付判断，Watcher 保存本轮状态与证据。完整记录见执行日志。'):i18n('worker/reviewer 的历史结论不能替代 watcher 的最终交付确认。完整记录见执行日志。')}</p></section>`;
}
function automaticRecoveryHTML(task){
 const recovery=task.automatic_recovery;
 if(recovery?.owner){
   const triggers={registration_changed:i18n('获准执行环境登记更新'),checks_changed:i18n('已批准检查更新'),user_input_changed:i18n('用户输入更新')};
   const facts=[[i18n('受阻派单'),recovery.task_id],[i18n('负责处理'),recovery.owner],
     [i18n('所需证据'),recovery.evidence_needed],[i18n('恢复条件'),triggers[recovery.trigger]]];
   return '<div class="detail-alert" role="status"><p>'+escape(recovery.detail||'')+'</p><dl>'+
     facts.filter(([,value])=>value).map(([label,value])=>'<dt>'+escape(label)+'</dt><dd>'+escape(value)+'</dd>').join('')+'</dl></div>';
 }
 if(!recovery?.action)return '';
 if(recovery.condition==='reviewer_report'&&!task.review_authorization_active)
   return i18nHTML('<p class="control-hint" role="status">等待授权自动续审。</p>');
 if(recovery.blocked)return i18nHTML`<p class="detail-alert" role="status">自动恢复遇到阻塞。 ${escape(recovery.error)}</p>`;
 const retryAt=Number(recovery.retry_at)*1000;
 const label=retryAt>Date.now()
   ? i18n`等待自动重试，最早 ${dateTimeLabel(retryAt)}。`
   : i18n('等待监督器再次尝试。');
 return `<p class="control-hint" role="status">${escape(label)}</p>`;
}
function checkpointHTML(id, c) {
  const cp=c.git_checkpoint||c;
  if(!cp.commit)return '';
  const branch=(cp.ref||'').replace(/^refs\/heads\//,'');
  return i18nHTML`<div class="conclusion-git"><button class="detail-button" data-id="${escape(id)}" data-git-record="${escape(cp.commit)}">查看本地提交 · ${escape(cp.commit.slice(0,12))} ↗</button><small>提交分支：${escape(branch||i18n('未记录分支'))}</small></div>`;
}
function watcherHTML(c) {
  const result=c.watcher_result||{};
  if(c.role!=='reviewer'||!result.status)return '';
  const rejected=result.status==='rejected';
  const text=rejected?i18n('系统未接受审计项关闭，仍需复核'):result.closed?.length?i18n`watcher 已登记关闭 ${result.closed.join(i18n('、'))}`:result.status==='applied'?i18n('watcher 已记录本轮审计反馈'):i18n('本轮未应用审计项关闭');
  return `<div class="watcher-outcome ${rejected?'rejected':'applied'}"><strong>${escape(text)}</strong> ${recordTime(result.at)}${result.reasons?.length?i18nHTML`<details><summary>查看系统处理原因</summary><ul>${result.reasons.map(r=>`<li>${escape(r)}</li>`).join('')}</ul></details>`:''}</div>`;
}
function gitHistoryHTML(task) {
  const history = task.git_history || {};
  const inputs=paginate('business-inputs',newestFirst((history.business_updates||[]).slice().reverse()),{rowHeight:72});
  const updates=inputs.total?i18nHTML`<section class="business-inputs"><h3>已自动衔接业务新提交 · ${escape(history.business_update_count||inputs.total)} 次</h3><p>原需求和未完成审核问题保留，变更后的代码重新开发、审核和验收。</p><ol data-page-list="business-inputs" start="${inputs.start+1}">${inputs.items.map(change=>`<li><code>${escape(change.before?.commit?.slice(0,12)||i18n('初始分支'))}</code> → <code>${escape(change.after?.commit?.slice(0,12))}</code><p>${recordTime(change.at)}</p></li>`).join('')}</ol>${inputs.controls}</section>`:'';
  if(history.approval_only&&!history.head)return updates+i18nHTML('<div class="git-history-empty">尚无审核通过的本地提交。当前改动仅有待审树快照，reviewer 与 watcher 验收通过后才提交业务代码及审计记录；失败反馈保存在任务运行记录。</div>');
  if (!history.enabled)
    return i18nHTML('<div class="git-history-empty">尚无项目 Git 记录；Git 项目使用新版监督器启动或恢复后，将逐轮保存改动和结论。</div>');
  const worker = history.last_worker || {};
  const page=paginate('git-history',(task.git_checkpoints || []).slice().reverse(),{rowHeight:210});
  const checkpoints=page.items;
  const branch = (history.ref || "").replace(/^refs\/heads\//, "");
  const business=history.last_business_commit||{};
  const target=history.business_head?.ref?.replace(/^refs\/heads\//,'');
  const publication=history.business_commits?i18nHTML`<p>业务分支：<code>${escape(target||i18n('尚未绑定'))}</code>；${business.commit?i18nHTML`最近业务提交：<code>${escape(business.commit)}</code> ${recordTime(business.at)}`:i18n('尚无通过验收的业务提交')}</p>`:i18nHTML('<p>历史任务仅保存审计快照；业务代码未自动提交到当前分支。</p>');
  return i18nHTML`${updates}<div class="git-history"><h3>项目 Git 追溯 · ${worker.commit ? i18n`第 ${worker.round} 轮 · ${escape(worker.commit.slice(0, 12))}` : i18n("已保存初始基线")}</h3>${publication}<p>审计结论保存在独立引用中；下方提交号用于追溯审核记录。</p><div class="git-history-ref">审计引用 <code>${escape(branch)}</code></div><p>记录目录：${escape(history.directory)}</p>${worker.diff_command ? i18nHTML`<p>最近一轮改动</p><pre>${escape(worker.diff_command)}</pre>` : ""}<ol data-page-list="git-history" start="${page.start+1}">${checkpoints.map((item) => i18nHTML`<li><strong>第 ${escape(item.round)} 轮 · ${item.role === "reviewer" ? i18n("reviewer 审查") : i18n("worker 执行")}</strong> · ${escape(item.status)} ${recordTime(item.at)}<p>${escape(item.summary)}</p>${checkpointHTML(task.id,item)}<code>${escape(item.commit)}</code><p>${escape(item.record)}</p>${item.role === "worker" ? i18nHTML`<span>变更文件：${escape((item.changed_files || []).join(i18n("、")) || i18n("本轮无源码变更"))}</span><pre>${escape(item.diff_command)}</pre>` : i18nHTML`<span>审查的 worker 提交：<code>${escape(item.base)}</code></span>`}</li>`).join("")}</ol>${page.controls}<p>更早的轮次可在目标项目目录执行 <code>git log ${escape(branch)}</code> 查看。</p></div>`;
}
function roleSceneHTML(name){
  const scenes={
    worker:'<rect class="scene-window" x="22" y="14" width="116" height="70" rx="8"/><path class="scene-divider" d="M22 30h116"/><circle cx="32" cy="22" r="2"/><circle cx="40" cy="22" r="2"/><circle cx="48" cy="22" r="2"/><path class="scene-code" d="m35 43 6 5-6 5m14 0h12"/><path class="scene-line line-one" d="M35 64h61"/><path class="scene-line line-two" d="M35 73h42"/><rect class="scene-cursor" x="67" y="42" width="5" height="12" rx="1"/>',
    reviewer:'<path class="scene-window" d="M47 12h49l20 20v53H47z"/><path class="scene-divider" d="M96 12v20h20"/><path class="scene-line" d="M59 42h38m-38 11h29m-29 11h35"/><rect class="scene-scan" x="48" y="35" width="67" height="12" rx="2"/><circle class="scene-lens" cx="109" cy="66" r="15"/><path class="scene-lens" d="m120 77 12 12"/><path class="scene-check" d="m102 66 5 5 9-10"/>',
    watcher:'<circle class="scene-orbit" cx="80" cy="49" r="36"/><circle class="scene-orbit" cx="80" cy="49" r="24"/><circle class="scene-orbit" cx="80" cy="49" r="12"/><path class="scene-axis" d="M36 49h88M80 5v88"/><g class="scene-sweep"><path d="M80 49V13A36 36 0 0 1 116 49Z"/><path class="scene-ray" d="M80 49V13"/></g><circle class="scene-signal signal-one" cx="99" cy="32" r="3"/><circle class="scene-signal signal-two" cx="65" cy="62" r="3"/><circle cx="80" cy="49" r="3"/>',
  };
  return `<svg class="role-scene" viewBox="0 0 160 98" fill="none" aria-hidden="true">${scenes[name]||scenes.reviewer}</svg>`;
}
function roleActivity(t,name,r,presentation){
  if(name==='referee')return {title:presentation.state==='running'?i18n('裁判正在安排恢复'):presentation.label,work:r.decision?.summary||r.current_work||i18n('仅在中断、连续失败或停滞时介入。')};
  if(presentation.state==='running'){
    if(name==='watcher'){
      const phase=t.health?.phase;
      const titles={working:i18n('跟进执行与检查点'),reviewing:i18n('等待独立审核结论'),refining_requirements:i18n('协调需求审核'),validating:i18n('运行验收检查'),publishing:i18n('保存审核通过的代码')};
      return {title:titles[phase]||i18n('监督任务运行'),work:taskNarrative(t).next};
    }
    const planning=name==='reviewer'&&t.health?.phase==='refining_requirements';
    const title=planning?i18n('正在梳理需求'):name==='reviewer'?i18n('正在核对代码与证据'):i18n('正在实现与验证');
    return {title,work:r.last_conclusion?.summary||title};
  }
  if(presentation.state==='waiting')return {title:presentation.label,work:r.wait_reason||i18n('收到下一项调度后继续。')};
  if(presentation.state==='paused')return {title:i18n('进度已保留'),work:i18n('任务恢复后继续，当前展示最近工作。')};
  if(presentation.state==='attention'||presentation.state==='error')return {title:presentation.label,work:t.failure?.reason||taskNarrative(t).next};
  return {title:presentation.label,work:r.last_conclusion?.summary||r.current_work||i18n('暂无工作记录')};
}
const phaseRoles={working:'worker',reviewing:'reviewer',refining_requirements:'reviewer',
  refereeing:'referee',validating:'watcher',publishing:'watcher',closing_agents:'watcher'};
function roleDetailsHTML(t) {
  const phaseRole=phaseRoles[t.health?.phase];
  return ["worker", "reviewer", ...(t.work?.roles?.referee ? ["referee"] : []), "watcher"].map(name => {
    const r = t.work?.roles?.[name] || {status:"not_started"};
    const staleRunning=phaseRole&&phaseRole!==name&&name!=='watcher'&&r.status==='running';
    const presentation=rolePresentation(t,name,staleRunning?{...r,status:'waiting'}:r);
    const current=presentation.state==='running'&&phaseRole===name;
    const motion=name==='watcher'&&!current&&presentation.state==='running'?'monitoring':presentation.state;
    const titles = {worker:i18n("任务实现"), reviewer:i18n("独立审查"), referee:i18n("异常恢复决策"), watcher:i18n("监督与调度")};
    const last = r.last_conclusion;
    const activity=roleActivity(t,name,r,presentation);
    const facts = name === "watcher"
      ? [[i18n("心跳"), r.heartbeat_age_s == null ? "—" : i18n`${duration(r.heartbeat_age_s)} 前`], [i18n("监督进程"), r.pid || "—"], [i18n("守护进程"), r.guardian_pid || "—"], [i18n("模型调用"), `${r.usage?.agent_calls || 0} / ${r.usage?.max_agent_calls || i18n("不限")}`], [i18n("恢复次数"), r.recovery_count || 0]]
      : [[i18n("执行器"), r.provider || "—"], [i18n("工作轮次"), r.round == null ? "—" : i18n`第 ${r.round} 轮`], [i18n("执行进程"), r.pid || "—"], [i18n("会话"), r.session_id || i18n("尚无会话")]];
    if(name === 'watcher'){
      const meter=r.usage?.provider_reported;
      if(meter)facts.push([i18n('后端已报告 token'),meter.tokens],[i18n('后端报告费用（保守累计）'),`$${meter.cost_usd}`],[i18n('未报告用量的调用轮次'),meter.unreported_turns]);
      if(t.quality_policy?.verified_progress)facts.push([i18n('无验证进展轮次'),t.quality_state?.no_progress_turns??t.health?.no_progress_turns??i18n('见监督状态')]);
    }
    if(name === 'reviewer'){
      facts[1][0] = r.status === 'running' ? i18n('当前审核轮次') : i18n('最近审核轮次');
      facts.push([i18n('周期审核'), r.every_worker_rounds == null ? i18n('未记录') : r.every_worker_rounds === 0 ? i18n('仅完成候选及阻塞') : i18n`每 ${r.every_worker_rounds} 轮`]);
      facts.push([i18n('审核间隔已累计'), r.rounds_since_review == null ? i18n('未记录') : i18n`${r.rounds_since_review} 轮${r.due ? i18n(' · 已达到阈值') : ''}`]);
    }
    const overview=name==='watcher'?[[i18n('最近心跳'),r.heartbeat_age_s==null?'—':i18n`${duration(r.heartbeat_age_s)} 前`],[i18n('模型调用'),`${r.usage?.agent_calls||0} / ${r.usage?.max_agent_calls||i18n('不限')}`]]:
      [[i18n('执行器'),r.provider||'—'],[i18n('工作轮次'),r.round==null?'—':i18n`第 ${r.round} 轮`]];
    return i18nHTML`<article class="role-card role-${name}" data-role="${name}" data-motion="${motion}"${current?' data-current-work="true"':''}><header class="role-card-title">
      <div class="role-card-name"><strong>${roleName(name)}</strong><small>${name} · ${titles[name]}</small></div>
      <div class="role-activity-scene">${roleSceneHTML(name)}<div class="role-scene-caption">${stateLabel(motion,activity.title)}</div></div>
      <span class="role-state">${stateLabel(motion,current?i18n('正在工作'):presentation.label)}</span>
    </header><div class="role-work"><span class="role-work-label">${current&&last&&name!=='watcher'?i18n('最近结论'):current?i18n('此刻正在做'):motion==='waiting'?i18n('为何等待'):i18n('当前说明')}</span><p class="role-current">${escape(activity.work)}</p><div class="role-work-flow" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div></div><dl class="role-overview">${overview.map(([k,v])=>`<div><dt>${k}</dt><dd>${escape(v)}</dd></div>`).join('')}</dl><footer class="role-card-footer"><details class="role-runtime" data-key="role-runtime-${name}"><summary>${i18n('运行详情')}</summary><dl>${facts.map(([k,v])=>`<div><dt>${k}</dt><dd>${escape(v)}</dd></div>`).join('')}</dl>${last?i18nHTML`<div class="role-last"><span>最近结论</span><p>${escape(last.summary)}</p>${watcherHTML(last)}${checkpointHTML(t.id,last)}</div>`:''}</details><button class="detail-button" data-role-focus="${name}">${i18n('工作记录')} ↗</button></footer></article>`;
  }).join("");
}
const stageTitles={
  refining_requirements:'梳理需求', working:'实现需求', validating:'进行检查',
  reviewing:'独立审查', publishing:'保存提交', closing_agents:'整理记录', refereeing:'裁判诊断',
};
const stageStatus={
  ready:'已就绪', needs_input:'需要补充信息', failed:'执行失败', pass:'已通过', passed:'已通过', approved:'已通过',
  revise:'需要修改', rejected:'未通过', done:'已完成', continue:'继续处理', blocked:'验收受阻',
  action_required:'待处理', interrupted:'已中断', stopped:'已停止', budget_exceeded:'预算已用尽',
  candidate_submitted:'候选已提交', review_passed:'独立复核通过', delivery_accepted:'Watcher 已登记验收',
};
let selectedStage=null;
function selectWorkflowStage(stage){
  selectedStage=stage===selectedStage?null:stage;
  resetPage('workflow');
}
function milestoneHTML(item){
  const {checks,commit}=item;
  const metadata=[roleName(item.role)];
  if(item.cycle)metadata.push(i18n`需求第 ${item.cycle} 批`);
  if(item.round)metadata.push(i18n`第 ${item.round} 轮`);
  if(item.task_id)metadata.push(item.task_id);
  if(item.tree)metadata.push(i18n('候选')+' '+item.tree.slice(0,12));
  if(item.status)metadata.push(Object.hasOwn(stageStatus,item.status)?i18n(stageStatus[item.status]):item.status);
  const summary=checks?i18n`通过 ${checks.passed} 项，共 ${checks.total} 项`+(checks.source_changed?i18n('。检查期间源码发生变化。'):''):item.summary;
  return `<li><div class="work-event-meta">${recordTime(item.at)}${metadata.map(value=>`<span>${escape(value)}</span>`).join('')}</div><p>${escape(summary)}${commit?` <code title="${escape(commit)}">${escape(commit.slice(0,12))}</code>`:''}</p></li>`;
}
function renderWorkflow(t, {role = "all", currentOnly = false, showRoles = true} = {}) {
  if (showRoles && $("#role-details")) stableHTML($("#role-details"), roleDetailsHTML(t));
  const phase = t.health.phase;
  const history=t.work?.stages||{};
  const stages=['refining_requirements','working','validating','reviewing','publishing','refereeing','closing_agents'];
  if(t.workflow && t.workflow!=='review-first')stages.splice(2,2,'reviewing','validating');
  stableHTML($("#workflow-stages"), stages.map((stage,i) => {
    const skipped=stage==='reviewing'&&t.work?.roles?.reviewer?.status==='disabled';
    const current=active(t)&&phase===stage&&!skipped;
    const count=history[stage]?.length||0;
    const latest=count?newestFirst(history[stage])[0].at:null;
    const complete=t.status==='done'&&count>0&&!skipped;
    const state=skipped?'idle':complete?'complete':current?taskMotion(t):t.status==='paused'?'paused':'idle';
    const label=skipped?i18n('未启用'):current?(state==='running'?i18n('正在执行'):state==='paused'?i18n('已暂停'):i18n('连接待确认')):count?i18n`${count} 条结论`:i18n('暂无结论');
    const time=count?`<small class="workflow-stage-time">${recordTime(latest)}</small>`:'';
    return `<button type="button" class="workflow-stage ${complete?'complete':current?'current':''}" data-workflow-stage="${stage}" data-role="${phaseRoles[stage]}" data-motion="${state}"${current?' aria-current="step"':''} aria-pressed="${stage===selectedStage}" aria-controls="detail-live"><span>${skipped?'—':complete?'✓':i+1}</span><span class="workflow-stage-label"><strong>${i18n(stageTitles[stage])}</strong><small>${stateLabel(state,label)}</small>${time}</span></button>`;
  }).join(''));
  const currentRound=Number(t.activity?.round);
  const group=selectedStage?history[selectedStage]||[]:stages.flatMap(stage=>history[stage]||[])
    .filter(item=>(role==='all'||item.role===role)&&(!currentOnly||(item.round!=null&&Number(item.round)===currentRound)));
  const items=newestFirst(group);
  const page=paginate('workflow',items,{rowHeight:100});
  const heading=selectedStage?i18n(stageTitles[selectedStage])+' · '+i18n('任务全程'):i18n('关键结论');
  stableHTML($("#detail-live"),`<h3 class="workflow-conclusions-title">${heading}</h3><ol class="work-events workflow-conclusions" data-page-list="workflow">${page.items.map(milestoneHTML).join('')||`<li class="live-empty">${i18n('暂无关键结论。')}</li>`}</ol>${page.controls}`);
  $$('[data-role-filter]').forEach(el=>el.classList.toggle('active',!selectedStage&&el.dataset.roleFilter===role));
}
function conclusionHTML(t, c) {
  return `<article class="conclusion-item" data-conclusion-role="${escape(c.role)}"><div class="conclusion-heading"><span class="conclusion-role ${escape(c.role)}">${c.role === "reviewer" ? i18n("reviewer · 审查结论") : i18n("worker · 执行结论")}</span><span>${c.index == null ? i18n("最近结论") : i18n`第 ${escape(c.index)} 轮`}</span><span class="subtle-badge">${escape(c.status === "done" ? i18n("完成") : c.status === "continue" ? i18n("继续处理") : c.status)}</span>${recordTime(c.concluded_at)}</div><p class="conclusion-summary">${escape(c.summary)}</p>${watcherHTML(c)}${c.reported_summary ? i18nHTML`<details><summary>reviewer 原始表述</summary><p>${escape(c.reported_summary)}</p></details>` : ""}${[[i18n("已完成"),c.done],[i18n("待解决"),c.gaps],[i18n("下一步"),c.next_actions],[i18n("阻塞"),c.blockers]].filter(([,values])=>values?.length).map(([label,values])=>`<div class="conclusion-field"><strong>${label}</strong><ul>${values.map(v=>`<li>${escape(v)}</li>`).join("")}</ul></div>`).join("")}${c.evidence?.length ? i18nHTML`<details data-key="evidence-${escape(c.role)}-${escape(c.index)}"><summary>验证依据 · ${c.evidence.length} 项</summary><ul>${c.evidence.map(e=>`<li>${escape(e)}</li>`).join("")}</ul></details>` : ""}${checkpointHTML(t.id,c)}</article>`;
}
function groupConclusions(items) {
  const groups = new Map();
  items.forEach((item, position) => {
    // Unknown rounds remain separate, so old checkpoints cannot imply a paired review.
    const key = item.index == null ? `unknown-${item.role}-${position}` : String(item.index);
    if(!groups.has(key))groups.set(key,{key,index:item.index,items:[]});
    groups.get(key).items.push(item);
  });
  return [...groups.values()].sort((a,b) => a.index == null ? (b.index == null ? 0 : 1) : b.index == null ? -1 : Number(b.index)-Number(a.index));
}
function roundHTML(t, group) {
  const title=group.index == null ? i18n('最近结论 · 未记录轮次') : i18n`第 ${escape(group.index)} 轮`;
  const roles=['worker','reviewer'];
  const records=roles.flatMap(role=>group.items.filter(c=>c.role===role));
  const badges=roles.map(role=>{
    const record=group.items.filter(c=>c.role===role).at(-1);
    const status=record ? record.status==='done'?i18n('完成'):record.status==='continue'?i18n('继续处理'):record.status||i18n('已记录') : i18n('暂无结论');
    return `<span class="round-role ${record?role:'missing'}">${role} · ${escape(status)}${record?` · ${recordTime(record.concluded_at)}`:""}</span>`;
  }).join('');
  return i18nHTML`<details class="conclusion-round" data-key="round-${escape(group.key)}"><summary><span class="round-title">${title}</span><span class="round-roles">${badges}</span><span class="round-toggle">查看详情</span></summary><div class="round-content">${records.map(c=>conclusionHTML(t,c)).join('')}${roles.filter(role=>!records.some(c=>c.role===role)).map(role=>i18nHTML`<p class="round-empty">此组暂无 ${role} 结论。</p>`).join('')}</div></details>`;
}
function renderConclusions(t, {groupByRound=false} = {}) {
  const items = (t.work?.conclusions || []).filter(c=>['worker','reviewer'].includes(c.role));
  const groups=groupByRound?groupConclusions(items):[];
  if ($('#conclusion-count')) $('#conclusion-count').textContent = groupByRound ? i18n`${groups.filter(g=>g.index!=null).length} 轮${groups.some(g=>g.index==null)?i18n(' · 含未标轮次记录'):''}` : items.length;
  const page=paginate('conclusions',groupByRound?groups:items.slice().reverse(),{rowHeight:75,unit:groupByRound?i18n('轮'):i18n('条')});
  const html = (groupByRound ? page.items.map(g=>roundHTML(t,g)) : page.items.map(c=>conclusionHTML(t,c))).join('') || i18nHTML('<p class="live-empty">尚无任务执行或审查结论。当前工作流会持续更新，轮次结束后在这里发布结论。</p>');
  const root=$('#detail-conclusions');root.dataset.pageList='conclusions';
  stableHTML(root,html+page.controls);
}

export {failureHTML,automaticRecoveryHTML,gitHistoryHTML,roleDetailsHTML,renderWorkflow,renderConclusions,selectWorkflowStage,requirementReviewHTML,fullLogURL};
