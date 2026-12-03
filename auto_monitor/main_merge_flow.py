"""Route post-commit merge verification to Worker and independent Reviewer."""
from pathlib import Path
from copy import deepcopy
from datetime import datetime, timezone
import json

from auto_monitor import candidate_checks, main_merge, pipeline_protocol
from auto_monitor.protocol_execution import invoke
from auto_monitor.storage import write_json
from auto_monitor.supervisor_models import BudgetExceeded, SessionCleanupError
from auto_monitor.workspace import LockError, file_snapshot


def begin(host, state):
    history=host.git_history
    if not host.config.auto_merge_main or not getattr(history,'business_commits',False):
        return True
    if history.business_head['ref']==main_merge.TARGET:
        state['main_merge']={'status':'merged','source_commit':history.business_head['commit'],
            'commit':history.business_head['commit'],'target_ref':main_merge.TARGET,'already_contained':True}
        return True
    commit=history.last_business_commit['commit']
    saved=state.get('main_merge') or {}
    if saved.get('source_commit')==commit and saved.get('status')=='merged':
        current=main_merge.git(host.config.cwd,'rev-parse','--verify',main_merge.TARGET,check=False)
        if current and main_merge.git(host.config.cwd,'merge-base',current,commit)==commit:
            return True
    plan=main_merge.prepare(host.config.cwd,host.run_dir,Path(state['execution_root']).parent,commit)
    plan['candidate_id']=candidate_checks.digest([plan['source_commit'],plan['target_before'],plan['commit']])
    state['main_merge']=plan
    if plan['status']=='merged':
        return True
    state['phase']='merge_execute'
    state['execution_root']=plan['execution_root']
    host._event('main_merge_prepared',source_commit=commit,target_before=plan['target_before'],commit=plan['commit'])
    return False


def advance(host,state,records):
    from auto_monitor.protocol_pipeline import _context, _input_revision, _persist, ROLE_CONTRACT
    phase=state['phase'];stage='execute' if phase=='merge_execute' else 'review'
    plan=state['main_merge'];index=state['round']
    if phase=='merge_publish':
        def boundary():
            host._process_control(active=True);host._check_budget()
            return (not host._stop and _input_revision(host)==state['input_revision']
                and host.git_history.business_head['commit']==plan['source_commit']
                and (not host.project or host.project.signature==state.get('project_signature')))
        try:
            observed=deepcopy(host.project.current) if host.project else None
            state['main_merge']=main_merge.apply(host.config.cwd,host.run_dir,plan,boundary=boundary)
            if host.project and host.project.manifest['source_ref']==main_merge.TARGET:
                host.project.observe(force=True)
                expected={**observed,'source_commit':plan['commit']}
                if expected==host.project.current:
                    host.project.mark_reviewed(host.project.signature)
                    state['project_signature']=host.project.signature
            state['phase']='publish'
            host._event('main_merge_completed',source_commit=plan['source_commit'],commit=plan['commit'],target='main')
        except (main_merge.MainWorkspaceBusy,LockError) as exc:
            host._main_merge_wait=True
            state.update(phase='wait',resume_phase=phase,wait_condition=str(exc))
            _persist(host,state,records)
            return host._finish('action_required',str(exc),records,None)
        except main_merge.MergeInputsChanged as exc:
            if host._stop:
                _persist(host,state,records)
                return host._finish('stopped',host._stop_reason or str(exc),records,None)
            state.update(phase='publish',requests=[str(exc)])
            state.pop('main_merge',None)
            host._event('main_merge_retry',reason=str(exc))
        _persist(host,state,records)
        host._main_merge_wait=False
        return None
    context=_context(host,state,stage)
    context.update(stage=phase,candidate_id=plan['candidate_id'],execution_source=plan['source_directory'],
                   source_directory=plan['source_directory'],publication_tree=plan['tree'],
                   candidate_git_tree=plan['tree'],main_merge=plan,
                   worker_report=plan.get('worker_report'),reviewer_report=plan.get('reviewer_report'))
    state['input_revision']=context['input_revision']
    context['task']={**context['task'],'kind':'verification','edit_files':[]}
    rules=('你是合并验证 Worker。任务代码已提交，但 main 尚未更新。'
        '只在 execution_source 的精确合并提交上执行 approved_check_commands 和受影响验证；'
        '源码和 Git refs 只读，脚本、构建和日志放 execution_root，编译缓存放 execution_cache。'
        '先检查已有执行产物，报告修正时不重复实际操作。报告实际命令、退出码及 stdout/stderr；'
        '返回 submit，失败也原样提交。不要检查原工作区来替代合并候选。' if stage=='execute' else
        '你是合并验证 Reviewer。只读核对 main_merge 中源提交、main 基线、合并提交及 Worker 原始执行结果。'
        '判断该精确合并版本是否满足本派单及回归要求。通过才 accept；失败、缺项用 revise 和 requests 转交 Worker；'
        '需要实现修复或调整文件范围时返回 dispatch，系统会交回规划 Reviewer。'
        '不能将未执行或失败结果算作通过。仅修改报告时不得重复验证。')
    prompt=ROLE_CONTRACT+'\n'+rules+'\n本轮结构化输入：\n'+json.dumps(context,ensure_ascii=False)
    turn=None
    try:
        turn=invoke(host,phase,prompt,index,verification=True)
        if turn.exit_code or turn.timed_out or turn.interruption:
            raise RuntimeError(turn.stderr or turn.interruption or f'角色进程退出 {turn.exit_code}')
        if stage=='execute' and host.config.provider.name=='paseo':
            copied=Path(state['execution_source'])
            expected={str(Path(path).relative_to(plan['source_directory'])):token for path,token in plan['source_snapshot'].items()}
            actual={str(Path(path).relative_to(copied)):token for path,token in file_snapshot(copied).items()}
            if actual!=expected:
                raise ValueError('合并验证的源码副本与指定提交不一致，须保持源码不变后重新验证。')
        message=pipeline_protocol.parse(turn.text,stage,task_id=host.function_tasks.current['id'],
            candidate_id=plan['candidate_id'],input_revision=state['input_revision'])
        if _input_revision(host)!=state['input_revision']:
            state.update(phase='plan',requests=['用户要求已更新，请保留已提交代码并修订剩余派单及合并验证。'])
        elif stage=='execute':
            plan.update(worker_report=message,worker_log=str(turn.output_path),worker_at=datetime.now(timezone.utc).isoformat())
            state['phase']='merge_review'
        elif message['action']=='accept':
            results=(plan.get('worker_report') or {}).get('execution_results',[])
            if not results or any(row['status']!='passed' or row['exit_code']!=0 for row in results):
                raise ValueError('合并接收须对应非空且全部通过的 Worker 执行记录；失败或未执行不能标为通过。')
            plan.update(reviewer_report=message,reviewer_log=str(turn.output_path),reviewer_at=datetime.now(timezone.utc).isoformat())
            plan.pop('error',None)
            state['phase']='merge_publish'
        elif message['action'] in ('revise','dispatch'):
            state.update(phase='execute' if message['action']=='revise' else 'plan',
                requests=['main 合并验证未接收：'+message['summary'],
                          '合并验证原始记录：'+str(host.run_dir/f'{index:03d}-main-merge.json'),*message['requests']])
            state.pop('main_merge',None)
        else:
            state.update(phase='wait',resume_phase=phase,wait_condition=message['wait_condition'])
        state.pop('captured_turn',None)
        plan.pop('format_attempts',None);plan.pop('transport_attempts',None)
        write_json(host.run_dir/f'{index:03d}-main-merge.json',plan,durable=True)
        _persist(host,state,records)
        if state['phase']=='wait':
            return host._finish('action_required','main 合并等待：'+state['wait_condition'],records,None)
    except BudgetExceeded:
        raise
    except (ValueError,RuntimeError) as exc:
        if host._stop_requested:
            state.update(phase='wait',resume_phase=phase)
            _persist(host,state,records)
            return host._finish('stopped',host._stop_reason,records,None)
        from auto_monitor.runtime_policy import transient_model_failure
        transient=transient_model_failure(turn.interruption if turn else '',str(exc))
        key='transport_attempts' if transient else 'format_attempts'
        plan[key]=plan.get(key,0)+1
        plan['error']=str(exc)
        # Captured successful results survive budget boundaries; rejected
        # reports retry only their own role and retain prior execution evidence.
        state.pop('captured_turn',None)
        if plan[key]<=2:
            _persist(host,state,records)
            host._retry_pause(plan[key],str(exc))
            return None
        host._model_transport_wait=transient
        host._session_cleanup_failed=isinstance(exc,SessionCleanupError)
        state.update(phase='wait',resume_phase=phase,error=str(exc))
        _persist(host,state,records)
        return host._finish('recovery_failed' if host._session_cleanup_failed else 'action_required',
                            'main 合并尚未完成，已保留提交及验证结果：'+str(exc),records,None)
