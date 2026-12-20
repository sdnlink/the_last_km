"""Invoke a role with a protocol envelope and the run's existing budget."""
from pathlib import Path
import time
import shutil
import json
import tempfile
from dataclasses import asdict

from auto_monitor import pipeline_protocol
from auto_monitor.handoff import definitions as handoff_definitions
from auto_monitor.isolation import EvidenceIsolation, ReviewIsolation
from auto_monitor.live import LiveOutput
from auto_monitor.providers import PreparedCommand, ProviderError, TurnResult, extract_error, extract_session_id, extract_text
from auto_monitor.storage import write_json
from auto_monitor.redaction import safe
from auto_monitor.supervisor_models import _CompletedTurn, SessionCleanupError
from auto_monitor.worker_cache import cargo_target


# AM-CONTRACT STRICT4: 外部上下文经脱敏及 JSON 角括号编码，保持对象语义和 data 边界。
def encode_role_data(context):
    return json.dumps(safe(context), ensure_ascii=False).replace('<', r'\u003c').replace('>', r'\u003e')


def invoke(host, stage, prompt, index, *, verification=False):
    captured = host._protocol_state.get('captured_turn', {})
    if captured.get('stage') == stage and captured.get('round') == index:
        value = dict(captured['turn'])
        value['output_path'] = Path(value['output_path'])
        host._event('protocol_role_result_reused', stage=stage, round=index)
        return _CompletedTurn(**value)
    merge_stage = stage in ('merge_execute','merge_review')
    schema_stage = {'merge_execute':'execute','merge_review':'review'}.get(stage,stage)
    role = handoff_definitions()['stages'][stage]['role'].lower()
    provider = host.config.provider if role == 'worker' else host.config.reviewer
    model = (host.config.model if role == 'worker' else
             host.config.referee_model or host._reviewer_model() if role == 'referee' else host._reviewer_model())
    effort = getattr(host.config, {'worker':'reasoning_effort', 'reviewer':'reviewer_reasoning_effort',
                                  'referee':'referee_reasoning_effort'}[role])
    extra = host.config.extra_args if role == 'worker' else host.config.reviewer_extra_args
    if provider.name == 'codex':
        from auto_monitor.requirement_files import active as requirement_files
        # Native image input reaches vision models directly, including readonly
        # planning/coverage turns. Other CLIs use their existing file-read tools.
        extra = list(extra)
        for item in requirement_files(host):
            for name in item.get('image_paths', []):
                extra.extend(['--image', name])
    # Each turn is a fresh independent session; close the previous daemon turn
    # before replacing its durable identity, so it remains recoverable on failure.
    session_id = host.worker_session_id if role == 'worker' else host._active_reviewer_id or host.reviewer_session_id
    if provider.name == 'paseo' and session_id:
        from auto_monitor.command_runner import _paseo_stop, _paseo_archive
        stopped = _paseo_stop(provider.binary, session_id, host.config.cwd)
        archived = _paseo_archive(provider.binary, session_id, host.config.cwd)
        if not stopped or not archived:
            raise SessionCleanupError(f'等待关闭上一角色会话 {session_id}：stop={stopped} archive={archived}')
        if role == 'worker':
            host.worker_session_id = ''
        else:
            host._active_reviewer_id = host.reviewer_session_id = ''
    host._process_control()
    host._check_budget(new_call=True)
    if host._stop:
        raise RuntimeError(host._stop_reason or '停止请求已生效')
    if role == 'worker':
        from auto_monitor.worker_cache import mark_used
        mark_used(host.config.cwd, host.run_dir)
    host._agent_calls += 1
    artifact = f'{index:03d}-{role}-{stage}-{host._agent_calls}'
    schema = host.run_dir / (artifact + '.schema.json')
    state = host._protocol_state
    bindings = {'task_id': (host.function_tasks.current or {}).get('id', ''),
                'candidate_id': (state.get('main_merge') or {}).get('candidate_id', '') if merge_stage else state.get('candidate_id', ''),
                'input_revision': state['input_revision']}
    if stage in ('plan', 'coverage'):
        bindings.update(task_id='', candidate_id='')
    accepted_ids = {row['task']['id'] for row in host.function_tasks.accepted}
    reference_ids = {task['id'] for task in (host.function_plan or {}).get('tasks', [])} - accepted_ids
    if stage in ('plan', 'review', 'coverage'):
        from auto_monitor.protocol_plans import draft
        reference_ids.update(row['id'] for row in draft(state).get('plan', [])
                             if len(row) > 1 and row['id'] not in accepted_ids)
    if host.function_tasks.current:
        reference_ids.add(host.function_tasks.current['id'])
    module_ids = None if stage in ('plan', 'coverage') else host.modules.items.keys()
    report_schema = pipeline_protocol.schema(schema_stage, bindings=bindings, reference_ids=reference_ids,
                                             module_ids=module_ids, issue_ids=[item['id'] for item in host.audit.items])
    write_json(schema, report_schema, durable=True)
    prompt_file = host.run_dir / (artifact + '-prompt.md')
    execution_cwd = Path(state['main_merge']['source_directory']) if merge_stage else host.config.cwd
    source_cwd = execution_cwd
    if role == 'worker' and verification and provider.name == 'paseo':
        # Daemon agents cannot be wrapped in this process's namespace. Give the
        # execution its own copy and keep the real project out of its write scope.
        from auto_monitor.workspace import file_snapshot
        root = Path(host._protocol_state['execution_root']) / 'source'
        if root.exists() or root.is_symlink():
            root = Path(tempfile.mkdtemp(prefix='source-', dir=root.parent))
        else:
            root.mkdir()
        for name in file_snapshot(source_cwd, ignore_dir=host.run_dir):
            source = Path(name)
            if source.is_file() and not source.is_symlink():
                destination = root/source.relative_to(source_cwd)
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(source, destination)
        execution_cwd = root
        host._protocol_state['execution_source'] = str(root)
        prefix, marker, body = prompt.partition('本轮结构化输入：\n')
        if marker:
            context, end = json.JSONDecoder().raw_decode(body)
            context['execution_source'] = str(root)
            prompt = prefix+marker+encode_role_data(context)+body[end:]
        prompt += '\n本轮 daemon Worker 的执行源码副本：' + str(root) + '。只在副本和 execution_root 执行；原项目保持只读。'
    prompt_file.write_text(prompt, encoding='utf-8')
    messages = host.directions.messages()
    host._direction_ids[role] = [m['id'] for m in messages]
    host._last_invocation = {'role': role, 'round': index, 'call': host._agent_calls,
                             'stage': stage, 'reasoning_effort': effort or '',
                             'requirement_revision': host.directions.revision(host.config.requirement)}
    if role == 'worker':
        host._last_worker_invocation = dict(host._last_invocation)
    host._write_state(host._records, 'running', 0, '', host._protocol_state.get('candidate_id', ''))
    live = LiveOutput(host.run_dir, role, index, provider.name)
    host._event('agent_start', role=role, round=index, provider=provider.name, stage=stage)
    prepared = PreparedCommand([])
    started = time.monotonic()
    completed = False
    result = TurnResult(text='', exit_code=127)
    host._protocol_role_active = True
    try:
        prepared = provider.start_command(prompt_file, execution_cwd, schema, model=model,
                                           extra_args=extra, read_only=role != 'worker')
        from auto_monitor.reasoning import apply as apply_reasoning
        prepared = apply_reasoning(prepared, provider.name, effort)
        if role != 'worker' and host._isolation:
            isolation = ReviewIsolation(execution_cwd,host.run_dir) if merge_stage else host._isolation
            prepared = isolation.wrap(prepared, provider.name)
        elif role == 'worker' and verification and provider.name != 'paseo':
            # Source remains read-only; tools, databases and logs live in the
            # declared execution root, not a separate manually registered task.
            isolation = EvidenceIsolation(execution_cwd, host.run_dir, Path(host._protocol_state['execution_root']),
                                          cache_cwd=host.config.cwd)
            prepared = isolation.wrap(prepared, provider.name)
        elif role == 'worker' and host._worker_isolation:
            prepared = host._worker_isolation.with_artifacts(prepared, provider.name,
                                                            Path(host._protocol_state['execution_root']))
        timeout = host.config.turn_timeout_s or (180 if stage == 'recover' else 1800)
        result = host._run_command(prepared, execution_cwd, timeout_s=timeout,
            idle_timeout_s=host.config.idle_timeout_s,
            detect_input_requests=False,
            should_stop=host._should_stop, on_child=host._remember_child,
            heartbeat=host._heartbeat, heartbeat_note=f'round {index}: {role} {stage} running',
            max_output_bytes=host.config.max_output_bytes,
            memory_bytes=host.config.memory_bytes, file_bytes=host.config.file_bytes,
            on_output=live.feed, network_retry_s=host.quality.config.get('network_retry_s', 120),
            environment={'CARGO_TARGET_DIR':str(cargo_target(host.config.cwd, host.run_dir))}
                        if role == 'worker' and provider.name != 'paseo' else None)
        completed = True
    except (OSError, ValueError, ProviderError) as exc:
        result = TurnResult(text='', stderr=str(exc), exit_code=127)
    finally:
        live.close()
        host._forget_child(completed=completed)
        if provider.name != 'paseo':
            host._protocol_role_active = False
    elapsed = time.monotonic() - started
    if (result.exit_code and getattr(host, '_space_exceeded', False) and not host._stop_requested):
        result.interruption = 'run storage budget'
    text, structured = extract_text(result.stdout)
    session = extract_session_id(result.stdout, result.stderr)
    if provider.name == 'paseo' and session:
        if role == 'worker':
            host.worker_session_id = session
        else:
            host._active_reviewer_id = session
        host._save_external_session(role, session)
        if not result.exit_code and not result.timed_out and not result.interruption:
            result = host._wait_for_paseo(provider, session, result, started, role, index)
        from auto_monitor.providers import paseo_transcript
        transcript = paseo_transcript(provider.binary, session, host.config.cwd) if not host._stop_requested else ''
        extracted, structured = extract_text(result.stdout)
        text = transcript or result.text or extracted
        elapsed = time.monotonic() - started
    elif provider.name == 'paseo' and not result.exit_code:
        result.exit_code, result.stderr = 1, 'Paseo 未返回 agentId，无法跟踪已启动角色。'
    host._protocol_role_active = provider.name == 'paseo' and 'Cannot stop interrupted Paseo' in (result.stderr or '')
    if result.exit_code and getattr(host, '_space_exceeded', False) and not host._stop_requested:
        result.interruption = 'run storage budget'
    output = host._write_turn_log(provider, prepared, role + '-' + stage + '-' + str(host._agent_calls),
                                 index, session, result, text, elapsed)
    host.meter.record(result.stdout)
    if (host.quality.config.get('max_tokens') and not host.meter.last_tokens_reported
            or host.quality.config.get('max_cost_usd') and not host.meter.last_cost_reported):
        host._meter_missing = True
    host._record_stage_elapsed(role, elapsed)
    host.directions.receipt(host._direction_ids[role], role, max(1, index), responded=not result.exit_code)
    turn = _CompletedTurn(text=text, session_id=session, exit_code=result.exit_code,
        timed_out=result.timed_out, elapsed_s=elapsed, output_path=output, command=prepared.argv,
        structured=structured or result.structured, stderr=extract_error(result.stderr, result.stdout),
        interruption=result.interruption)
    value = asdict(turn)
    value.update(output_path=str(output), command=[])
    host._protocol_state['captured_turn'] = {'stage': stage, 'round': index, 'turn': value}
    write_json(host.run_dir/'protocol-pipeline.json', safe(host._protocol_state), durable=True)
    host._check_budget()
    if turn.interruption == 'run storage budget' and not host._stop_requested and host._stop_reason == 'runtime budget':
        host._stop, host._stop_reason = False, ''
    return turn
