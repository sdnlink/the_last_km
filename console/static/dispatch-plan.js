import {i18n,i18nHTML} from './i18n.js';
import {escape,recordTime,stateLabel} from './ui.js';

const labels={accepted:i18n('已验收'),active:i18n('当前派单'),waiting:i18n('待派发')};
const changeStatus={pending:'待合入计划',applied:'已合入计划',rejected:'未通过校验',stale:'待重新核对',needs_referee:'待裁判处理',awaiting_user:'待用户确认范围'};
const changeKind={coverage_gap:'需求漏项',evidence_gap:'验收补证',dependency:'依赖调整',scope_change:'新增范围'};
const list=items=>items?.length?'<ul>'+items.map(text=>`<li>${escape(text)}</li>`).join('')+'</ul>':i18nHTML('<p>无</p>');
export function dispatchPlanHTML(data) {
  const notice=data.plan_state==='disabled'?i18n('此任务未启用逐函数派单。'):!data.complete?
    i18n('完整函数计划尚未生成。下方展示已保存的派单；启用完整计划并恢复任务后，reviewer 会在安全审核边界补齐剩余计划。'):
    data.plan_state==='needs_review'?i18n('已保存完整计划，当前审核尚未就绪，待派发项暂不启动。'):
    i18n('reviewer 已保存完整函数计划。按计划顺序逐项验收后派发；待派发项尚未通过验收。');
  const rows=data.items.map(row=>{
    const task=row.task;
    const targets=task.targets||[{file:task.file,symbol:task.symbol}];
    return i18nHTML`<details class="dispatch-task" data-key="dispatch:${escape(task.id)}"><summary><span class="dispatch-status ${escape(row.status)}">${stateLabel(row.status==='accepted'?'complete':'waiting',labels[row.status]||row.status)}</span><strong>${escape(task.id)}</strong><span>${escape(task.objective)}</span>${recordTime(row.at)}${row.time_source==='reviewer_report'?i18n('（原 Reviewer 接收时间）'):''}</summary><div class="dispatch-task-body"><p>执行顺序 ${row.position} · 模块 ${escape(task.module_id)} · ${task.kind==='verification'?i18n('纯验收'):task.kind==='integration'?i18n('集成派单'):i18n('函数派单')}${row.accepted_round?i18n` · 第 ${row.accepted_round} 轮验收`:''}</p><h4>目标文件与函数</h4>${list(targets.map(target=>`${target.file} · ${target.symbol}`))}${task.edit_files?.length?i18nHTML`<h4>允许整文件修改</h4>${list(task.edit_files)}`:''}<h4>输入</h4><p>${escape(task.inputs)}</p><h4>预期输出</h4><p>${escape(task.outputs)}</p><h4>边界与约束</h4>${list(task.boundaries)}<h4>验证要求</h4>${list(task.verification)}<h4>前置依赖</h4>${list(task.depends_on)}<h4>关联验收条目</h4>${list((row.criteria||[]).map(item=>`${item.id}${item.text?' · '+item.text:''}`))}<h4>批准检查编号</h4>${list(task.check_ids)}<h4>测试文件</h4>${list(task.test_files)}${row.revalidation?.length?i18nHTML`<h4>已有验收记录待补验的条目</h4>${list(row.revalidation.map(item=>`${item.criterion_id} · ${item.task_id}`))}`:''}${row.evidence?.length?i18nHTML`<h4>验收证据</h4>${list(row.evidence)}`:''}${row.protocol_approval?i18nHTML`<h4>Reviewer 接收记录</h4><p>${escape(row.protocol_approval.review_log)}</p>`:''}${row.verification&&Object.keys(row.verification).length?i18nHTML`<h4>历史 Watcher 检查记录</h4>${list(Object.entries(row.verification).map(([id,log])=>`${id} · ${log}`))}`:''}</div></details>`;
  }).join('');
  const changes=(data.plan_changes||[]).map(row=>{
    const status=row.follow_up_accepted?'补项已验收':changeStatus[row.status];
    return i18nHTML`<li><strong>${escape(i18n(changeKind[row.kind]))}</strong> · ${escape(i18n(status))}
      <p>${escape(row.summary)}</p><small>${recordTime(row.at)} · ${escape([row.source_task_id,row.criterion_id,row.follow_up].filter(Boolean).join(' · '))}</small>
      ${row.affected_task_ids?.length?i18nHTML`<p>受影响派单 ${escape(row.affected_task_ids.join('、'))}</p>`:''}
      ${row.quote?i18nHTML`<p>引用原文「${escape(row.quote)}」</p>`:''}
      ${row.reason?`<p>${escape(row.reason)}</p>`:''}
      ${row.status==='awaiting_user'?i18nHTML('<p>如同意增加这项范围，请在追加需求中明确需要的行为。</p>'):''}</li>`;
  }).join('');
  const revisions=data.plan_revision?i18n` · 计划版本 ${data.plan_revision.slice(0,12)}`:'';
  return {notice:notice+revisions,changes:changes?i18nHTML`<details><summary>计划变更 · ${data.plan_change_count} 项</summary><ul>${changes}</ul></details>`:'',
    rows:rows||i18nHTML('<p class="muted">当前筛选下没有派单。</p>')};
}
