import {i18n} from './i18n.js';
import {escape,recordTime,stateLabel} from './ui.js';

export function assignmentAcceptanceText(item) {
  if(item.protocol_approval)return i18n('Reviewer 已接收 Worker 执行报告');
  if(item.verification)return Object.entries(item.verification).map(([id,log])=>id+i18n(' 通过（')+log+i18n('）')).join(i18n('、'));
  return i18n('历史语义审核');
}

export function protocolPipelineHTML(task) {
  if(task.pipeline_mode!=='protocol')return '';
  const value=task.protocol_pipeline||{};
  const merge=value.main_merge||{};
  const branch=(merge.target_ref||'refs/heads/main').replace(/^refs\/heads\//,'');
  const phases={done:'Reviewer 已接收交付',plan:'Reviewer 正在规划',coverage:'Reviewer 正在独立复核覆盖',execute:'Worker 正在执行',review:'Reviewer 正在审核',recover:'Referee 正在诊断',publish:'正在登记交付',merge_execute:i18n`Worker 正在验证 ${branch} 合并版本`,merge_review:i18n`Reviewer 正在审核 ${branch} 合并验证`,merge_publish:i18n`正在合并到 ${branch}`,wait:'等待已说明的外部条件'};
  const phase=task.status==='done'?'done':task.status==='action_required'?'wait':value.phase;
  const report=value.worker_report;
  const arbitration=value.review_arbitration;
  const guardHTML=(value.review_guard||[]).length?`<h4>${i18n('重复审查约束')}</h4><ul>${value.review_guard.map(row=>`<li>${escape(row.task_id||i18n('规划与覆盖'))} · ${escape(row.stage)} · ${i18n('本次未通过次数：')}${escape(row.since_arbitration)} / ${escape(row.limits?.total??10)} · ${i18n('累计仲裁次数：')}${escape(row.arbitrations)}</li>`).join('')}</ul>`:'';
  const arbitrationHTML=arbitration?`<h4>${i18n('重复审查仲裁')} ${recordTime(arbitration.decided_at||arbitration.at)}</h4><p>${escape(i18n(arbitration.reason))} · ${escape(arbitration.status==='requested'?i18n('等待 Referee 仲裁'):i18n('Referee 已给出恢复路径'))}</p>${arbitration.summary?`<p>${escape(arbitration.summary)}</p>`:''}`:'';
  const mergeHTML=merge.commit?`<h4>${escape(i18n`自动合并到 ${branch}`)} ${recordTime(merge.merged_at||merge.at)}</h4><p>${escape(merge.status==='merged'?i18n`已合并到 ${branch}`:i18n('合并版本待验证'))} · <code>${escape(merge.commit)}</code></p>${merge.error?`<p>${escape(merge.error)}</p>`:''}`:'';
  const root=value.worker_report_root||value.execution_root||'';
  const executionURL=path=>{
    if(!path)return '';
    let relative=path;
    const bases=[value.execution_base,`${task.run_dir}/worker-execution`].filter(Boolean).map(base=>base+'/');
    const base=bases.find(base=>path.startsWith(base));
    if(base)relative=path.slice(base.length);
    else if(!path.startsWith('/'))relative=`${value.worker_report_round??value.round}/${path}`;
    else return escape(path);
    return `<a href="/api/tasks/${encodeURIComponent(task.id)}/worker-artifact?path=${encodeURIComponent(relative)}" target="_blank" rel="noopener noreferrer">${escape(path)}</a>`;
  };
  const results=(report?.execution_results||[]).map(result=>`<details><summary>${stateLabel(result.status==='passed'?'complete':result.status==='failed'?'error':'attention',result.status==='passed'?i18n('Worker 报告通过'):result.status==='failed'?i18n('Worker 报告失败'):i18n('Worker 报告受阻'))} · ${escape(result.check_id||i18n('执行记录'))}</summary><pre class="requirement-text">${escape(result.command)}</pre><p>${i18n('实际退出码：')}${escape(result.exit_code??i18n('未执行'))}</p><p>stdout：${executionURL(result.stdout)||i18n('无')}<br>stderr：${executionURL(result.stderr)||i18n('无')}</p>${result.artifacts?.length?'<ul>'+result.artifacts.map(path=>`<li>${executionURL(path)}</li>`).join('')+'</ul>':''}</details>`).join('');
  const conclusion=(label,report,at)=>report?`<h4>${i18n(label)} ${recordTime(at)}</h4><p>${escape(report.action)} · ${escape(report.summary)}</p>`:'';
  return `<section class="protocol-pipeline"><h3>${i18n('角色职责流水线')}</h3>${mergeHTML}${guardHTML}${arbitrationHTML}<p>${escape(i18n(phases[phase]||phase||i18n('等待派单')))} · ${recordTime(task.updated_at)}</p><p>${i18n('Worker 执行全部实现、测试、环境准备和取证；Reviewer 判断验收；Watcher 校验协议并转交流程。')}</p>${value.requests?.length?`<h4>${i18n('转交 Worker 的要求')}</h4><ul>`+value.requests.map(text=>`<li>${escape(text)}</li>`).join('')+'</ul>':''}${report?`<h4>${i18n('Worker 执行报告')} ${recordTime(value.worker_report_at)}</h4><p>${escape(report.summary)}</p><p>${i18n('取证目录：')}${escape(root)}</p>${results||`<p>${i18n('尚无执行结果；是否满足验收由 Reviewer 判断。')}</p>`}`:''}${conclusion('Reviewer 结论',value.reviewer_report,value.reviewer_report_at)}${conclusion('Referee 结论',value.referee_report,value.referee_report_at)}</section>`;
}
