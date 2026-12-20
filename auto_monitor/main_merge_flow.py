# AM-CONTRACT FLOW-24: 合入执行和复审的阶段遵循共享规则。 验收 FLOW2。
"""Route post-commit merge verification to Worker and independent Reviewer."""
from pathlib import Path
from copy import deepcopy
from datetime import datetime, timezone
import json

from auto_monitor import candidate_checks, controller_checks, development_sequence, main_merge, pipeline_protocol
from auto_monitor.protocol_execution import encode_role_data, invoke
from auto_monitor.handoff import build as role_handoff
from auto_monitor.storage import write_json
from auto_monitor.supervisor_models import BudgetExceeded, SessionCleanupError
from auto_monitor.task_types import guidance as task_guidance
from auto_monitor.workspace import LockError, file_snapshot
from auto_monitor.worker_artifacts import directory as worker_artifact_directory
from auto_monitor.workflow_routes import transition


def target_ref(host):
    return host.project.manifest['source_ref'] if host.project else main_merge.TARGET


def _accepted_results(worker_report, reviewer_report):
    results=(worker_report or {}).get('execution_results',[])
    selected=reviewer_report['execution_results'] if any(
        row['status']!='passed' or row['exit_code']!=0 for row in results) else results
    if not selected or any(row['status']!='passed' or row['exit_code']!=0 for row in selected):
        raise ValueError('请在 execution_results 引用本轮 Worker 报告中用于验收的最终通过记录，并说明历史失败的处理结果；仅修正报告。')
    accepted=[]
    for row in selected:
        fields=('check_id','command','exit_code','status','artifacts')
        if not row['artifacts']:
            fields+=('stdout','stderr')
        original=next((item for item in results if all(item[key]==row[key] for key in fields)),None)
        if original is None:
            raise ValueError('Reviewer 选择的检查编号、命令、退出状态和产物引用须对应 Worker 已有通过记录；仅修正报告。')
        accepted.append(original)
    return accepted


def request_repair(state, message):
    """A role requests implementation; preserve the failed merge and unlock planning."""
    state['merge_repair_proposal'] = deepcopy(message)
    if state.get('pending_publication'):
        state['pending_publication']['repair_required'] = message['summary']
    state.update(phase='plan', requests=list(message['requests']))


def begin(host, state):
    history=host.git_history
    if not host.config.auto_merge_main or not getattr(history,'business_commits',False):
        return True
    target=target_ref(host)
    if history.business_head['ref']==target:
        state['main_merge']={'status':'merged','source_commit':history.business_head['commit'],
            'commit':history.business_head['commit'],'target_ref':target,'already_contained':True}
        return True
    commit=history.last_business_commit['commit']
    saved=state.get('main_merge') or {}
    if saved.get('source_commit')==commit and saved.get('status')=='merged' and saved.get('target_ref',main_merge.TARGET)==target:
        current=main_merge.git(host.config.cwd,'rev-parse','--verify',target,check=False)
        if current and main_merge.git(host.config.cwd,'merge-base',current,commit)==commit:
            return True
    plan=main_merge.prepare(host.config.cwd,host.run_dir,worker_artifact_directory(host.config.cwd,host.run_dir),
                           commit,target_ref=target)
    plan['task_id']=host.function_tasks.current['id']
    plan['candidate_id']=candidate_checks.digest([target,plan['source_commit'],plan['target_before'],plan['commit']])
    if saved.get('commit')==plan['commit'] and saved.get('tree')==plan.get('tree') and saved.get('worker_report'):
        plan['previous_verification']={key:saved.get(key) for key in (
            'candidate_id','target_ref','target_before','commit','tree','worker_report','worker_log','execution_root')}
    state['main_merge']=plan
    if plan['status']=='merged':
        return True
    state['phase']='merge_execute'
    state['execution_root']=plan['execution_root']
    host._event('main_merge_prepared',source_commit=commit,target_ref=target,target_before=plan['target_before'],commit=plan['commit'])
    return False


def advance(host,state,records):
    from auto_monitor.protocol_pipeline import _context, _input_revision, _persist, merge_context, ROLE_CONTRACT
    phase=state['phase'];stage='execute' if phase=='merge_execute' else 'review'
    plan=state['main_merge'];index=state['round']
    if plan.get('target_ref',main_merge.TARGET)!=target_ref(host):
        if begin(host,state):
            state['phase']='publish'
        state['requests']=['按任务创建时记录的原分支 '+target_ref(host)+' 重新绑定合并候选，复用同一提交的既有验证。']
        _persist(host,state,records)
        return None
    if phase=='merge_publish':
        controller_checks.require(host, state, merge=True)
        development_sequence.check(host, state)
        def boundary():
            host._process_control(active=True);host._check_budget()
            controller_checks.require(host, state, merge=True)
            development_sequence.check(host, state)
            return (not host._stop and _input_revision(host)==state['input_revision']
                and host.git_history.business_head['commit']==plan['source_commit']
                and (not host.project or host.project.signature==state.get('project_signature')))
        try:
            observed=deepcopy(host.project.current) if host.project else None
            state['main_merge']=main_merge.apply(host.config.cwd,host.run_dir,plan,boundary=boundary)
            if host.project and host.project.manifest['source_ref']==plan.get('target_ref',main_merge.TARGET):
                host.project.observe(force=True)
                expected={**observed,'source_commit':plan['commit']}
                if expected==host.project.current:
                    host.project.mark_reviewed(host.project.signature)
                    state['project_signature']=host.project.signature
            state['phase']='publish'
            host._event('main_merge_completed',source_commit=plan['source_commit'],commit=plan['commit'],
                        target=plan.get('target_ref',main_merge.TARGET).removeprefix('refs/heads/'))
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
            host._event('main_merge_retry',reason=str(exc))
        _persist(host,state,records)
        host._main_merge_wait=False
        return None
    context=_context(host,state,stage)
    context['approved_check_commands'] = controller_checks.commands(host, merge=True)
    context.update(stage=phase,candidate_id=plan['candidate_id'],execution_source=plan['source_directory'],
                   source_directory=plan['source_directory'],publication_tree=plan['tree'],
                   candidate_git_tree=plan['tree'],main_merge=merge_context(plan),
                   worker_report=plan.get('worker_report'),reviewer_report=plan.get('reviewer_report'))
    context['merge_operation']='update_branch' if plan['target_before'] else 'create_branch'
    context['merge_requests']=plan.get('requests', [])
    context['report_error']=plan.get('error', '')
    context['previous_attempt_log']=plan.get(stage+'_attempt_log', '')
    previous = getattr(host, '_last_invocation', {})
    if (not context['previous_attempt_log'] and plan.get('error')
            and previous.get('round') == index and previous.get('stage') == phase):
        # Old checkpoints did not retain a merge retry log binding. Recover
        # only the exact last invocation, never another candidate's report.
        role = 'worker' if stage == 'execute' else 'reviewer'
        log = host.run_dir/f'{index:03d}-{role}-{phase}-{previous["call"]}.log'
        try:
            bindings = json.loads(log.with_suffix('.schema.json').read_text())['properties']
            bound = (bindings['candidate_id'].get('enum') == [plan['candidate_id']]
                     and bindings['task_id'].get('enum') == [host.function_tasks.current['id']])
        except (OSError, ValueError, KeyError, TypeError):
            bound = False
        if bound and log.is_file():
            context['previous_attempt_log'] = str(log)
        elif bound and log.with_name(log.name+'.gz').is_file():
            context['previous_attempt_log'] = str(log.with_name(log.name+'.gz'))
    state['input_revision']=context['input_revision']
    context['task']={**context['task'],'kind':'verification','edit_files':[]}
    saved_review=plan.get('reviewer_report') or {}
    if phase=='merge_review' and saved_review.get('action')=='accept':
        controller_checks.require(host, state, merge=True)
        try:
            message=pipeline_protocol.parse(json.dumps(saved_review),stage,
                task_id=host.function_tasks.current['id'],candidate_id=plan['candidate_id'],
                input_revision=state['input_revision'], module_ids=host.modules.items,
                issue_ids={item['id'] for item in host.audit.items})
            accepted=_accepted_results(plan.get('worker_report'),message)
        except ValueError:
            pass
        else:
            plan['accepted_execution_results']=accepted
            plan.pop('error',None)
            plan.pop('format_attempts',None)
            state['phase']='merge_publish'
            host._event('main_merge_review_reused',commit=plan['commit'],review_log=plan.get('reviewer_log',''))
            _persist(host,state,records)
            return None
    rules=('你是合并验证 Worker。任务代码已提交，main_merge.target_ref 指定的原分支尚未更新。'
        '只在 execution_source 的精确合并提交上执行 approved_check_commands 和受影响验证；'
        '源码和 Git refs 只读，脚本、构建和日志放 execution_root，编译缓存放 execution_cache。'
        '构建工具需要在源码目录生成文件时，在 execution_root 准备可写源码副本，先核对路径、模式和内容与合并树一致；'
        '只允许构建生成文件，记录实际源码目录和候选绑定，不修改原合并副本或 refs。'
        '优先使用已有成功环境；已有记录表明宿主依赖不足时，不反复在相同环境冷编译。'
        '编译依赖跨轮次复用 execution_cache，不为每轮复制整套缓存；交付二进制另存 execution_root 并记录指纹。'
        'Cargo 缓存使用 build_cache.native_target 或 build_cache.container_target，容器绑定后设置 CARGO_TARGET_DIR；'
        '禁止用轮次、候选号或 main-merge 临时目录名创建新的完整编译缓存。'
        '容器按宿主 UID/GID 运行，避免缓存产生 root 所有的文件。'
        '先检查已有执行产物，报告修正时不重复实际操作。报告实际命令、退出码及 stdout/stderr；'
        '按 merge_requests 补齐本合并候选的缺项，复用 worker_report 中仍适用的结果。'
        'previous_verification 保存同一 commit/tree 的已有检查；核对原始产物后复用，并按当前 candidate_id 提交报告。'
        '返回 submit，失败也原样提交。不要检查原工作区来替代合并候选。' if stage=='execute' else
        '你是合并验证 Reviewer。只读核对 main_merge 中源提交、目标原分支基线、合并提交及 Worker 原始执行结果。'
        '当前是更新目标分支之前的审核，accept 后程序才更新 ref；合并后的 ref/reflog 由后续发布保存，不能要求先更新才能接收。'
        'merge_operation=create_branch 表示首次创建目标分支，target_before 为空是合法状态。'
        '目标基线是源提交的祖先时可快进，commit 等于 source_commit、单父提交均合法。'
        '核对候选及检查即可；首次创建时没有旧目标分支基线。'
        '判断该精确合并版本是否满足本派单及回归要求。通过才 accept；失败、缺项用 revise 和 requests 转交 Worker；'
        '需要实现修复或调整文件范围时返回 dispatch，系统会交回规划 Reviewer。'
        'Worker 报告若保留了失败尝试，核对每项失败是否已由后续实际结果解决；'
        '接收时在 execution_results 选取采用的最终通过记录，原样保留检查编号、命令、退出状态及 artifacts。'
        '说明失败与最终结果的对应关系；原失败记录继续保存在 Worker 报告中。'
        '不能将未执行或失败结果算作通过。仅修改报告时不得重复验证。')
    if host.config.task_type == 'code':
        rules += '\n' + task_guidance(host.config.task_type, phase)
    context['handoff']=role_handoff(context,phase,repair_only=bool(plan.get('error')))
    prompt=('本轮身份是 '+context['handoff']['recipient']['role']+'，阶段是 '+phase+'。沿 handoff 的身份、权限、版本和允许动作处理，不能切换成其他角色。\n'
            +ROLE_CONTRACT+'\n'+rules+'\n<data>\n本轮结构化输入：\n'+encode_role_data(context)+'\n</data>')
    if stage == 'execute':
        prompt += ('\n合并验证源码只读。若失败需要修改源码或测试，返回 replan，提供失败证据与最小修复范围；'
                   '程序先交 Referee 裁决；裁决为 replan 后才交规划 Reviewer 授权实现。')
    if plan.get('error'):
        prompt += ('\n本轮报告修正原因：'+plan['error']+
                   '\n先读取 previous_attempt_log。仅修正报告或补齐明确缺项，保留已有实际执行结果，不重复已完成验证。')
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
            candidate_id=plan['candidate_id'],input_revision=state['input_revision'], module_ids=host.modules.items,
            issue_ids={item['id'] for item in host.audit.items})
        # Keep the actual result even if an amendment arrived during the call.
        # Replanning must not discard costly execution evidence or fabricate a
        # fresh approval for the new input revision.
        if stage == 'execute':
            plan.update(worker_report=message,worker_log=str(turn.output_path),worker_at=datetime.now(timezone.utc).isoformat())
        else:
            plan.update(reviewer_report=message,reviewer_log=str(turn.output_path),reviewer_at=datetime.now(timezone.utc).isoformat())
            if message['action'] in ('revise', 'dispatch'):
                plan['requests'] = message['requests']
            if message['action'] == 'dispatch':
                state['merge_repair_proposal'] = message
        if stage=='execute' and message['action']=='replan':
            state.update(phase=transition(phase, 'Worker', 'replan', 'recover'),
                         failed_stage=phase, error=message['summary'], requests=message['requests'])
            host._event('worker_plan_revision_requested', task_id=message['task_id'], target='referee', stage=phase)
        elif _input_revision(host)!=state['input_revision']:
            state.update(phase='plan',requests=['用户要求已更新，请保留已提交代码并修订剩余派单及合并验证。'])
        elif stage=='execute' and message['action']=='submit':
            state['phase'] = transition(phase, 'Worker', 'submit', 'merge_checking')
        elif message['action']=='accept':
            controller_checks.require(host, state, merge=True)
            plan['accepted_execution_results']=_accepted_results(plan.get('worker_report'),message)
            plan.pop('error',None)
            state['phase'] = transition(phase, 'Reviewer', 'accept', 'merge_publish')
        elif message['action'] in ('revise','dispatch'):
            target = 'merge_execute' if message['action'] == 'revise' else 'plan'
            state.update(phase=transition(phase, 'Reviewer', message['action'], target),
                requests=['原分支合并验证未接收：'+message['summary'],
                          '合并验证原始记录：'+str(host.run_dir/f'{index:03d}-main-merge.json'),*message['requests']])
        else:
            state.update(phase=transition(phase, 'Worker' if stage == 'execute' else 'Reviewer', 'wait', 'wait'),
                         resume_phase=phase, wait_condition=message['wait_condition'])
        state.pop('captured_turn',None)
        plan.pop('format_attempts',None);plan.pop('transport_attempts',None)
        plan.pop('format_stage',None)
        plan.pop('error',None)
        if stage=='review':
            from auto_monitor.review_guard import observe
            observe(host,state,phase,message,log=str(turn.output_path))
        write_json(host.run_dir/f'{index:03d}-main-merge.json',plan,durable=True)
        _persist(host,state,records)
        if state['phase']=='wait':
            return host._finish('action_required','原分支合并等待：'+state['wait_condition'],records,None)
    except BudgetExceeded:
        raise
    except (ValueError,RuntimeError) as exc:
        if turn:
            plan[stage+'_attempt_log'] = str(turn.output_path)
        if host._stop_requested:
            state.update(phase='wait',resume_phase=phase)
            _persist(host,state,records)
            return host._finish('stopped',host._stop_reason,records,None)
        from auto_monitor.runtime_policy import transient_model_failure
        transient=transient_model_failure(turn.interruption if turn else '',str(exc))
        key='transport_attempts' if transient else 'format_attempts'
        plan[key]=plan.get(key,0)+1
        plan['error']=str(exc)
        if not transient:
            plan['format_stage']=phase
        # Captured successful results survive budget boundaries; rejected
        # reports retry only their own role and retain prior execution evidence.
        state.pop('captured_turn',None)
        if transient and state.get('review_arbitration_pending'):
            from auto_monitor.review_guard import activate
            activate(host,state)
            _persist(host,state,records)
            return None
        if plan[key]<=2:
            _persist(host,state,records)
            host._retry_pause(plan[key],str(exc))
            return None
        host._model_transport_wait=transient
        host._session_cleanup_failed=isinstance(exc,SessionCleanupError)
        state.update(phase='wait',resume_phase=phase,error=str(exc))
        _persist(host,state,records)
        return host._finish('recovery_failed' if host._session_cleanup_failed else 'action_required',
                            '原分支合并尚未完成，已保留提交及验证结果：'+str(exc),records,None)
