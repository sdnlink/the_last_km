"""Recovery decisions and evidence archiving."""

from __future__ import annotations

import json
import os
from pathlib import Path

from auto_monitor.providers import ProviderError
from auto_monitor.workspace import workspace_fingerprint
from auto_monitor.storage import write_json
from auto_monitor.failures import classify, daily_model_limit
from auto_monitor.redaction import redact
from auto_monitor import candidate_checks
from auto_monitor import assignment_delivery, field_executors, field_handoff, recovery_wait, referee, stop_incident
from auto_monitor import browser_execution, referee_wait
from auto_monitor.supervisor_models import RecoveryError, RefereeRedirect, RunReport, SessionCleanupError
from auto_monitor.command_runner import _paseo_archive, _paseo_stop
from auto_monitor.runtime_policy import transient_model_failure


class RefereeRecovery:
    """Recovery decisions and evidence archiving."""

    @staticmethod
    def _recovery_candidate(record):
        context = record.watcher_result.get('candidate_checks', {}).get('context', {})
        return {'round': record.index, 'task_id': record.verdict.task_id or '', 'tree': record.tree,
                'workspace_fingerprint': record.tree,
                'candidate_git_tree': context.get('candidate_git_tree', ''),
                'publication_tree': context.get('publication_tree', ''),
                'checks': record.watcher_result.get('candidate_checks', {}).get('digest', '')}

    def _referee_handoff(self, role, index, tree):
        decision = self._referee_decision or {}
        binding = decision.get('handoff', {})
        if (binding.get('role') == role and binding['round'] == index and binding['tree'] == tree
                and binding['task_digest'] == candidate_checks.digest(self.function_tasks.current)
                and binding['revision'] == self.directions.revision(self.config.requirement)['sha256']
                and binding['checks_digest'] == candidate_checks.digest([self.config.checks, self.config.check_source_aliases])
                and not self._business_head_changed()):
            return {**binding, **{key: decision[key] for key in ('id', 'task_id', 'action', 'instructions', 'evidence')}}
        return {}

    def _referee_wait_conditions(self, context, candidate):
        if context['kind'] == 'project_dependencies':
            return ['project_dependencies']
        if context['kind'] == 'dispatch_preflight':
            return ['dispatch_preflight']
        if context['kind'] == 'external_assignment_failure':
            return ['operator']
        available = ['operator']
        if context['task'] and self._function_gate and self._missing_dispatch_inputs(context['task']):
            available.append('dispatch_inputs')
        if candidate:
            receipt = candidate.watcher_result.get('candidate_checks', {})
            statuses = [row['status'] for row in receipt.get('checks', [])]
            if statuses and statuses[-1] == 'environment_unavailable' and set(statuses) <= {'passed', 'environment_unavailable'}:
                available.append('check_environment')
            handoff = field_handoff.read(self.run_dir)
            if field_handoff.matches_checkpoint(
                    handoff, task=context['task'], round_index=candidate.index, tree=candidate.tree,
                    checks_digest=receipt.get('digest'), directions=self._dispatch_directions
                    ) and self._field_execution_ready(handoff):
                available.append('field_receipt')
        return available

    def _field_execution_ready(self, handoff):
        name = os.environ.get(browser_execution.ENV)
        if not name:
            return field_handoff.has_executable_wait(handoff)
        try:
            catalog = browser_execution.cases(Path(name), self.config.cwd)
        except (OSError, ValueError):
            catalog = {}
        return field_handoff.has_executable_wait(handoff, browser_ready=lambda item:
            not item.get('claim') and browser_execution.executable_case(catalog, handoff, item))

    def _apply_referee_wait(self, decision, context):
        if context['kind'] in {'dispatch_preflight', 'external_assignment_failure'}:
            return  # The dispatch gate persists the underlying condition.
        self._stop = True
        self._stop_reason = 'Referee waiting for prerequisite: ' + decision['instructions']
        condition = decision.get('wait_for')
        if condition in {None, 'operator'}:
            referee_wait.save(self.run_dir, self.config.cwd, context, decision)
        if condition == 'check_environment':
            self._stop_reason = 'Acceptance environment unavailable; ' + decision['instructions']
        if condition in {None, 'dispatch_inputs'} and context['task'] and self._function_gate:
            missing = self._missing_dispatch_inputs(context['task'])
            if missing:
                self._stop_reason = self._wait_for_dispatch_inputs(context['task'], missing)
                self._referee_dispatch_wait = True

    def _recovery_context(self, kind, reason, archive=None, candidate=None):
        tree = workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
        revision = self.directions.revision(self.config.requirement)['sha256']
        current = self.function_tasks.current
        context = {'kind': kind, 'tree': tree, 'task': current,
                   'cycle': len(self.requirement_cycles) + 1, 'revision': revision,
                   'provider_config': self._provider_config(), 'checks': self.config.checks,
                   'referee_model': self.config.referee_model or self._reviewer_model()}
        if self.project:
            context['project_inputs'] = self._referee_project_inputs()
        if kind in {'planning', 'stopped_incident'} and (conflict := self.requirements_review.get('candidate_conflict')):
            if conflict.get('current_tree') == tree:
                context['candidate_conflict'] = conflict
        if kind in {'planning', 'stopped_incident'} and self.function_plan:
            accepted = {row['task']['id'] for row in self.function_tasks.accepted}
            context['pending_assignments'] = {task['id']: candidate_checks.digest(task)
                for task in self.function_plan['tasks'] if task['id'] not in accepted}
        if kind == 'browser_evidence':
            context['browser_failure'] = candidate_checks.digest(reason)
        elif kind == 'external_assignment_failure' and current:
            context['external_assignment_failure'] = assignment_delivery.linked_failure(
                self.config.assignment_deliveries, current['id'], self.run_dir)
        elif kind == 'project_dependencies':
            context['project_dependencies'] = sorted(
                (row['id'], row['status']) for row in self.project.current.get('peers', [])
                if row['id'] in self.project.waiting())
        if archive:
            context['field_binding'] = archive['binding']
        elif candidate is not None:
            context['candidate'] = self._recovery_candidate(candidate)
            if kind == 'verification_evidence':
                context['verification_receipt'] = context['candidate']['checks']
        return context

    def _referee_project_inputs(self):
        self.project.observe(force=True)
        return candidate_checks.digest([self.project.signature, self.project.local_changes])

    def _verify_referee_inputs(self, context, action=None):
        if (workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != context['tree']
                or self.directions.revision(self.config.requirement)['sha256'] != context['revision']
                or self._business_head_changed()):
            raise ValueError('Referee inputs changed; decision was not applied')
        if self.project:
            if self._referee_project_inputs() != context.get('project_inputs'):
                raise ValueError('裁判工作期间，并行项目的输入发生变化。请按最新输入重新诊断。')
            if self.project.needs_review and action not in {None, 'replan', 'wait'}:
                raise ValueError('并行项目的输入仍需审核。请安排 Reviewer 复核后再继续。')

    def _resume_referee_decision(self, records):
        if not self.config.referee or not self.config.reviewer or self._stop:
            return
        for browser in (False, True):
            journal = referee.Journal(self.run_dir, browser=browser)
            try:
                tickets = journal.read()['decisions']
            except (OSError, ValueError):
                continue
            if not tickets:
                continue
            ticket = tickets[-1]
            kind = ticket.get('incident')
            if not kind or kind == 'stopped_incident' or ticket['status'] not in {'requested', 'captured'}:
                continue
            reason = ticket['reason']
            fallback = {}
            if browser:
                fallback = field_handoff.pending_fallback(field_handoff.read(self.run_dir))
                if not fallback or ticket.get('browser_failure') != candidate_checks.digest(self._field_failure(fallback)[0]):
                    continue
            checkpoint = ticket.get('candidate')
            candidate = None
            if checkpoint:
                candidate = next((row for row in reversed(records) if row.role == 'worker'
                                  and self._recovery_candidate(row) == checkpoint), None)
                if candidate is None:
                    self._event('referee_recovery_stale', decision_id=ticket['id'], reason='候选轮次或检查回执已变化。')
                    continue
            context = self._recovery_context(kind, reason, candidate=candidate)
            if ticket.get('browser_failure'):
                context['browser_failure'] = ticket['browser_failure']
            if referee.incident_key(context) != ticket['key']:
                continue
            if not checkpoint:
                current = context['task'] or {}
                candidate = next((row for row in reversed(records) if row.role == 'worker'
                                  and row.tree == context['tree'] and (row.verdict.task_id or '') == current.get('id', '')), None)
            action = self._consult_referee(kind, reason, records, candidate=candidate, saved_context=context)
            if kind == 'project_dependencies' and not self._stop_requested:
                # Let the dependency gate refresh the wait before finalizing.
                self._stop = False
            if browser and (action in referee.LOCAL_CHECK_ACTIONS | {'replan'}
                            or self._stop_reason.startswith('Referee waiting for prerequisite:')):
                field_handoff.finish_fallback(self.run_dir, fallback)
            return

    def _diagnose_saved_stop(self, records, incident, previous_scope):
        if not (self.config.referee and incident.get('phase') == 'pending' and not self._stop
                and incident.get('scope') == previous_scope and incident.get('inputs') == recovery_wait.inputs(self.run_dir)):
            return
        self._process_control(active=True)
        if self._stop:
            return
        tree = workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
        task = self.function_tasks.current or {}
        candidate = next((row for row in reversed(records) if row.role == 'worker' and row.tree == tree
                          and (row.verdict.task_id or '') == task.get('id', '') and not row.failure
                          and not row.interruption and not row.timed_out and not row.exit_code), None)
        reason = incident['summary']
        context = self._recovery_context('stopped_incident', reason, candidate=candidate)
        context['stopped_incident'] = incident
        self._event('stop_incident_dispatched', task_id=task.get('id', ''), incident=incident['key'],
                    summary=reason)
        action = self._consult_referee('stopped_incident', reason, records, candidate=candidate, saved_context=context)
        if not (self._stop_requested or self._stop_reason.startswith('裁判模型服务暂不可用')):
            stop_incident.finish(self.run_dir, incident, action or 'wait')
            self._event('stop_incident_diagnosed', task_id=task.get('id', ''), action=action or 'wait',
                        incident=incident['key'])

    @staticmethod
    def _field_failure(fallback):
        evidence = {key: fallback[key] for key in ('failures', 'waiting', 'registration') if key in fallback}
        external = any(item.get('kind') in {'deployment', 'observation'} for item in evidence.get('failures', {}).values())
        reason = ('现场补证未完成。请核对最新用户要求与当前依赖，安排可执行的补证或独立派单。'
                  if external else '浏览器自动用例未完成。请确定可执行的补证路径。')
        return reason + json.dumps(evidence, ensure_ascii=False), evidence

    def _field_fallback_route(self, fallback, records, candidate):
        if not fallback:
            return '', {}
        reason, evidence = self._field_failure(fallback)
        if fallback.get('role') != 'referee' or not self.config.referee:
            return '', evidence
        route = candidate.watcher_result.get('referee_route', {})
        decision = self._referee_decision or {}
        if (route.get('action') == 'retry_reviewer' and route.get('fallback_key') == fallback.get('key')
                and decision.get('incident') == 'browser_evidence' and decision.get('id') == route.get('id')):
            return '' if decision.get('handoff') else decision['instructions'], evidence
        context = self._recovery_context('browser_evidence', reason, candidate=candidate)
        action = self._consult_referee('browser_evidence', reason, records, candidate=candidate, saved_context=context)
        if action in referee.LOCAL_CHECK_ACTIONS | {'replan'} or self._stop_reason.startswith('Referee waiting for prerequisite:'):
            field_handoff.finish_fallback(self.run_dir, fallback)
        elif self._stop and not self._stop_requested:
            journal = referee.Journal(self.run_dir, browser=True)
            key = referee.incident_key(context)
            ticket = next((item for item in reversed(journal.read()['decisions']) if item['key'] == key), {})
            if ticket.get('status') == 'failed':
                instructions = '现场补验尚未完成，裁判未能安排恢复。等待可用执行器登记或收到有效回执后继续。'
                referee_wait.save(self.run_dir, self.config.cwd, context, {
                    'instructions': instructions,
                    'prerequisite': {'task_id': (context['task'] or {}).get('id', ''),
                                     'trigger': 'registration_changed', 'owner': '执行环境管理员',
                                     'evidence_needed': '与当前候选和交接修订匹配的补验回执'},
                })
                field_handoff.finish_fallback(self.run_dir, fallback)
                self._stop_reason = instructions
        if action in referee.LOCAL_CHECK_ACTIONS | {'replan'}:
            raise RefereeRedirect(reason)
        if self._stop and not self._stop_reason:
            self._stop_reason = reason
        return '', evidence

    def _referee_evidence_handoff(self, candidate):
        if candidate is None:
            raise ValueError('缺少补验所需的原候选。')
        self._supplemental_check_context(candidate)
        value = field_handoff.read(self.run_dir)
        state = self.directions.read('state.json', 32 * 1024 * 1024)
        if (not value.get('automatic') or value.get('binding') != field_handoff.binding(state)
                or not field_handoff.matches_checkpoint(value, task=self.function_tasks.current,
                    round_index=candidate.index, tree=candidate.tree,
                    checks_digest=self._recovery_candidate(candidate)['checks'], directions=self._dispatch_directions)):
            raise ValueError('补验合约须绑定当前候选的自动交接。')
        return value

    def _referee_executor_options(self, candidate):
        try:
            value = self._referee_evidence_handoff(candidate)
            capabilities = field_executors.capabilities(self.config.cwd)
        except ValueError:
            return {}
        options = []
        for item in value['items']:
            if any(item.get(key) for key in ('receipt', 'claim', 'case_id', 'executor_task', 'allow_manual', 'source_task_id')):
                continue
            names = [name for kind, name in capabilities if kind == item['kind']
                     and (not item.get('executor_contract') or item.get('capability') != name)]
            if names:
                options.append(dict(item_id=item['id'], kind=item['kind'], capabilities=names,
                                    evidence_needed=item.get('evidence_needed', item['title'])))
        return {'revision': value['revision'], 'binding': value['binding'], 'items': options} if options else {}

    def _apply_executor_contract(self, candidate, ticket):
        with self.directions.lock():
            value = self._referee_evidence_handoff(candidate)
            if ticket.get('evidence_handoff') != {key: value[key] for key in ('binding', 'revision')}:
                raise ValueError('交接版本已变化，须重新核对补验合约。')
            options = {row['item_id']: row['capabilities']
                       for row in self._referee_executor_options(candidate).get('items', [])}
            items = {item['id']: item for item in value['items']}
            contract = {'decision_id': ticket['id'], 'incident': ticket['key']}
            for row in ticket['decision']['executor_assignments']:
                ident, capability = row['item_id'], row['capability']
                item = items.get(ident, {})
                if item.get('executor_contract') == contract and item.get('capability') == capability:
                    continue
                if capability not in options.get(ident, []):
                    raise ValueError('交接项或执行能力已变化，须重新核对补验合约。')
                item.update(capability=capability, executor_contract=contract)
                (value.get('failed_cases') or {}).pop(ident, None)
            fallback = field_handoff.pending_fallback(value)
            if fallback:
                value['fallback'] = {**fallback, 'status': 'handled'}
                value['fallback_history'] = list(dict.fromkeys([*value.get('fallback_history', []), fallback['key']]))
            write_json(self.run_dir / field_handoff.FILE, value, durable=True)

    def _referee_check_additions(self, candidate, decision, kind):
        if candidate is None or kind not in {'planning', 'verification_evidence', 'browser_evidence', 'stopped_incident'}:
            raise ValueError('当前故障没有可补验的已保存候选。')
        value = field_handoff.read(self.run_dir)
        if kind == 'browser_evidence' or field_handoff.matches_checkpoint(
                value, task=self.function_tasks.current, round_index=candidate.index, tree=candidate.tree,
                checks_digest=self._recovery_candidate(candidate)['checks'], directions=self._dispatch_directions):
            value = self._referee_evidence_handoff(candidate)
            if any(item['kind'] != 'observation' or any(item.get(key) for key in ('receipt', 'claim', 'executor_task', 'case_id'))
                   for item in value['items']):
                raise ValueError('该交接已有执行绑定，须沿原路径核实结果。')
        if decision['action'] == 'run_git_tree_checks':
            return self._git_tree_supplements(candidate, decision['git_tree_checks'])
        return self._supplemental_check_additions(candidate, decision['supplemental_checks'])

    def _consult_referee(self, kind, reason, records, *, candidate=None, archive=None, saved_context=None):
        """Apply one bounded scheduling decision without granting acceptance."""
        if not self.config.referee or self.config.no_review or not self.config.reviewer or self._stop:
            return ''
        self._process_control()
        if self._stop or (kind in {'worker_failure', 'reviewer_failure'} and classify(reason)[1] == 'stop'):
            return ''
        context = saved_context or self._recovery_context(kind, reason, archive, candidate)
        browser_recovery = kind == 'browser_evidence'
        journal = referee.Journal(self.run_dir, archive=bool(archive), browser=browser_recovery)
        try:
            ticket = journal.begin(context, reason, once=bool(archive), resume=self.config.resume)
        except (OSError, ValueError, RecursionError) as exc:
            self.log('Referee recovery unavailable: ' + str(exc))
            if archive:
                return ''
            self._stop = True
            self._stop_reason = 'Referee recovery unavailable: ' + str(exc)
            return ''
        if ticket is None:
            if archive or kind == 'verification_evidence':
                return ''
            self._event('referee_recovery_unchanged', incident=kind, reason=reason)
            self._stop = True
            self._stop_reason = '同一故障的裁判处理尚未完成或已失败。已保留进度，等待新的证据或执行条件。'
            return ''
        index_base = 940000 if browser_recovery else 930000 if archive else 920000
        ident = ticket['id']
        index = index_base + ident if ident < 10000 else ident * 10 + index_base // 10000 + 10_000_000
        if ticket['status'] == 'captured':
            if archive:
                try:
                    return self._apply_referee_archive(journal, ticket, archive, records, candidate)
                except (OSError, ValueError, KeyError) as exc:
                    journal.update(ticket['id'], 'failed', error=redact(str(exc))[:4000])
                    self._event('referee_rejected', decision_id=ticket['id'], reason=str(exc))
                    return ''
            try:
                return self._apply_recovery_decision(journal, ticket, context, records, candidate)
            except ValueError as exc:
                journal.update(ticket['id'], 'failed', error=redact(str(exc))[:4000])
                self._event('referee_rejected', decision_id=ticket['id'], reason=str(exc))
                return ''
        self._check_budget(new_call=True)
        diagnosis = {**context, 'incident': reason, 'original_requirement': self.config.requirement,
            'acceptance': self.config.acceptance, 'requirements_review': self.requirements_review,
            'original_plan': self.function_plan, 'assignments': self.function_tasks.export(),
            'modules': self.modules.export(), 'audit_issues': self.audit.export(), 'usage': self._usage(),
            'recent_records': [record for record in RunReport('', 0, '', '', records[-8:]).to_dict()['records']],
            'prior_decisions': journal.read()['decisions'][-13:-1],
            'already_applied_actions': journal.actions_applied(ticket)}
        diagnosis['available_wait_conditions'] = self._referee_wait_conditions(context, candidate)
        if archive:
            diagnosis['archive_request'] = archive
        if kind in {'planning', 'verification_evidence', 'browser_evidence', 'stopped_incident'}:
            if options := self._git_tree_check_options(candidate):
                diagnosis['git_tree_check_options'] = options
        evidence_options = {}
        if kind in {'verification_evidence', 'browser_evidence'}:
            evidence_options = self._referee_executor_options(candidate)
            diagnosis['evidence_executor_options'] = evidence_options.get('items', [])
        if kind == 'publication_conflict' and candidate:
            diagnosis['publication_conflict'] = candidate.watcher_result.get('publication_conflict')
        if kind == 'plan_dependency':
            diagnosis['plan_changes'] = self._plan_change_context()
        if kind == 'project_dependencies':
            diagnosis['dependencies'] = [row for row in self.project.current.get('peers', [])
                                         if row['id'] in self.project.waiting()]
            diagnosis['decision_correction'] = (
                '核对前置任务的失败原因或预算状态，给出可在前置任务执行的恢复步骤。'
                '使用 project_dependencies 等待前置任务正式交付。')
        if candidate is not None and (receipt := candidate.watcher_result.get('candidate_checks')):
            diagnosis['available_checks'] = self._candidate_receipt_summary(receipt)
        schema = self.schema_path
        path = self.run_dir / 'referee.schema.json'
        write_json(path, referee.SCHEMA)
        self.schema_path = path
        self._event('referee_start', incident=kind, decision_id=ticket['id'])
        provider = self.config.reviewer
        model = self.config.referee_model or self._reviewer_model()
        extra_args = self.config.reviewer_extra_args
        try:
            for attempt in range(2):
                provider.validate_review(extra_args)
                turn = self._invoke(provider, referee.prompt(diagnosis), '', role='referee', index=index,
                    model=model, extra_args=extra_args, read_only=True)
                self._process_control()
                if self._stop:
                    return ''
                self._verify_referee_inputs(context)
                if turn.exit_code or turn.timed_out or turn.interruption:
                    daily_limit = daily_model_limit(turn.stderr)
                    if daily_limit or transient_model_failure(turn.interruption, turn.stderr):
                        backup = self.config.provider
                        if (attempt == 0 and self.quality.config.get('referee_transport_fallback')
                                and backup.name != provider.name and backup.name != 'paseo'):
                            provider, model, extra_args = backup, self.config.model, []
                            self._event('referee_provider_fallback', decision_id=ticket['id'], provider=provider.name)
                            continue
                        if not archive:
                            if daily_limit:
                                self._model_retry_delay = 3600
                            self._stop = True
                            self._stop_reason = '裁判模型服务暂不可用。已保存原任务和裁判请求，服务恢复后继续。'
                            return ''
                    raise ValueError('Referee did not finish: ' + (turn.stderr or turn.interruption or str(turn.exit_code)))
                decision = referee.parse(turn.text)
                action = decision['action']
                if self.project and self.project.needs_review and action not in {'replan', 'wait'} and attempt == 0:
                    diagnosis['decision_correction'] = '并行项目的输入仍需审核。请安排 Reviewer 复核或说明具体等待条件。'
                    self._event('referee_decision_repair', decision_id=ticket['id'], action=action)
                    continue
                correction = self._referee_wait_correction(decision, context, evidence_options, candidate) if not archive else ''
                if correction:
                    if attempt == 0:
                        diagnosis['decision_correction'] = correction
                        self._event('referee_decision_repair', decision_id=ticket['id'], action=action)
                        continue
                    items = evidence_options.get('items', [])
                    if items and all(len(item['capabilities']) == 1 for item in items):
                        decision = {**decision, 'action': 'dispatch_evidence', 'wait_for': '', 'prerequisite': None,
                                    'summary': '按登记的唯一可用能力派发补验。',
                                    'instructions': correction,
                                    'executor_assignments': [
                                        {'item_id': item['item_id'], 'capability': item['capabilities'][0]}
                                        for item in items]}
                    elif context.get('candidate_conflict'):
                        decision = {**decision, 'action': 'replan', 'wait_for': '', 'prerequisite': None,
                                    'summary': '对候选冲突安排新编号的复验。',
                                    'instructions': correction}
                    elif 'field_receipt' in diagnosis['available_wait_conditions']:
                        decision = {**decision, 'wait_for': 'field_receipt', 'prerequisite': None,
                                    'summary': '等待已登记执行路径返回同一候选的回执。',
                                    'instructions': correction}
                    else:
                        raise ValueError(correction)
                    action = decision['action']
                if (action == 'wait' and decision.get('wait_for', 'operator') not in diagnosis['available_wait_conditions']
                        or kind == 'project_dependencies' and action != 'wait'):
                    if attempt == 0:
                        diagnosis['decision_correction'] = (
                            '等待条件尚未登记。回执等待须有已绑定且未失败的执行任务或浏览器用例。'
                            '若原检查已运行但缺少本地观测，请安排 Reviewer 按同一候选提交本地补验。'
                            '仅在确实需要用户提供外部条件时选择 operator。')
                        self._event('referee_decision_repair', decision_id=ticket['id'], action=action)
                        continue
                    raise ValueError('裁判引用了当前任务未登记的等待条件。')
                if ((archive and action not in {'archive_checks', 'wait'})
                        or (not archive and action == 'archive_checks')):
                    raise ValueError('The selected action is unavailable for this incident')
                if kind in {'reviewer_failure', 'browser_evidence'} and action == 'retry_worker':
                    raise ValueError('Review transport failure cannot authorize repeating implementation')
                if kind == 'planning' and action not in referee.LOCAL_CHECK_ACTIONS | {'replan', 'wait'}:
                    raise ValueError('Failed planning requires replanning or a concrete external prerequisite')
                if kind == 'plan_dependency' and action not in {'replan', 'wait'}:
                    if attempt == 0:
                        diagnosis['decision_correction'] = '请调整受影响派单的前置依赖，或说明需要等待的已登记条件。'
                        continue
                    raise ValueError('派单依赖冲突须先调整计划或等待已登记的前置条件。')
                if kind == 'dispatch_preflight' and action not in {'replan', 'wait'}:
                    raise ValueError('派前条件未满足，须等待登记就绪或安排独立派单。')
                if kind == 'external_assignment_failure' and action not in {'replan', 'wait'}:
                    raise ValueError('关联任务失败，须安排独立派单或等待关联任务恢复。')
                if action == 'queue_evolution' and (kind != 'stopped_incident'
                        or not context['stopped_incident'].get('monitor_fault')):
                    if attempt == 0:
                        diagnosis['decision_correction'] = '请按原项目诊断。只有具备监督器异常记录的停点可提交进化。'
                        continue
                    raise ValueError('没有可追溯的监督器异常。')
                if kind == 'verification_evidence' and action == 'retry_worker':
                    raise ValueError('当前派单为只读补验，应安排补验、复核或调整后续计划。')
                if kind == 'publication_conflict' and action not in {'retry_worker', 'replan', 'wait'}:
                    if attempt == 0:
                        diagnosis['decision_correction'] = '发布树尚未生成，请安排定向集成或调整前置依赖。'
                        continue
                    raise ValueError('发布冲突须先处理重叠改动，之后才能补验。')
                if action in referee.LOCAL_CHECK_ACTIONS | {'dispatch_evidence'}:
                    try:
                        if action == 'dispatch_evidence':
                            options = {row['item_id']: row['capabilities']
                                       for row in diagnosis.get('evidence_executor_options', [])}
                            if any(row['capability'] not in options.get(row['item_id'], [])
                                   for row in decision['executor_assignments']):
                                raise ValueError('请引用对应交接项中列出的获准执行能力。')
                        else:
                            self._referee_check_additions(candidate, decision, kind)
                            if kind == 'planning':
                                self._approved_brief_for_candidate_review()
                    except ValueError as exc:
                        if attempt == 0:
                            diagnosis['decision_correction'] = str(exc)
                            self._event('referee_decision_repair', decision_id=ticket['id'], action=action)
                            continue
                        raise
                if action == 'retry_reviewer' and (candidate is None or candidate.failure or candidate.interruption
                                                 or candidate.exit_code or candidate.timed_out):
                    raise ValueError('Reviewer retry requires an intact submitted worker candidate')
                if (action == 'retry_reviewer' and candidate_checks.observed_assertion_failure(
                        candidate.watcher_result.get('candidate_checks', {}), self.run_dir)):
                    raise ValueError('Failing behavioral assertions require implementation repair or replanning')
                if action == 'replan' and self.config.workflow != 'review-first':
                    raise ValueError('Referee replanning requires the review-first workflow')
                if not archive and journal.already_applied(ticket, action):
                    if attempt == 0:
                        diagnosis['decision_correction'] = '同一故障已执行过该动作，请使用不同的处理方式或指出具体等待条件。'
                        self._event('referee_decision_repair', decision_id=ticket['id'], action=action)
                        continue
                    raise ValueError('同一故障已执行过这项恢复动作，需要新的证据或另一种处理方式。')
                break

            # Save the decision before changing any scheduling state. A crash
            # here must not issue the same model call again on restart.
            captured = {'decision': decision, 'output_file': turn.output_path.name}
            if action == 'dispatch_evidence':
                captured['evidence_handoff'] = {key: evidence_options[key] for key in ('binding', 'revision')}
            if archive:
                captured['archive'] = archive
            journal.update(ticket['id'], 'captured', **captured)
            if archive:
                self.directions.receipt(self._direction_ids['referee'], 'referee', index, responded=True)
                return self._apply_referee_archive(journal, {**ticket, **captured}, archive, records, candidate)
            self.directions.receipt(self._direction_ids['referee'], 'referee', index, responded=True)
            return self._apply_recovery_decision(journal, {**ticket, **captured}, context, records, candidate)
        except (ValueError, ProviderError, OSError, KeyError) as exc:
            if not archive and isinstance(exc, (OSError, KeyError)):
                raise
            journal.update(ticket['id'], 'failed', error=str(exc)[:4000])
            self._event('referee_rejected', decision_id=ticket['id'], reason=str(exc))
            if archive:
                return ''
            self._stop = True
            self._stop_reason = 'Referee recovery rejected: ' + str(exc)
            return ''
        finally:
            self.schema_path = schema
            if self.config.reviewer.name == 'paseo' and self._active_reviewer_id:
                stopped = _paseo_stop(self.config.reviewer.binary, self._active_reviewer_id, self.config.cwd)
                archived = _paseo_archive(self.config.reviewer.binary, self._active_reviewer_id, self.config.cwd)
                if not stopped or not archived:
                    raise SessionCleanupError('裁判会话尚未关闭或归档，清理后继续原任务。')
                self._active_reviewer_id = ''

    def _apply_recovery_decision(self, journal, ticket, context, records, candidate):
        decision = ticket['decision']
        kind, tree, action = context['kind'], context['tree'], decision['action']
        self._verify_referee_inputs(context, action)
        options = (self._referee_executor_options(candidate) if kind in {'browser_evidence', 'verification_evidence'}
                   and action == 'wait' else {})
        if correction := self._referee_wait_correction(decision, context, options, candidate):
            raise ValueError(correction)
        if (action == 'wait' and decision.get('wait_for') == 'field_receipt'
                and 'field_receipt' not in self._referee_wait_conditions(context, candidate)):
            raise ValueError('当前交接没有可等待的执行回执，请重新安排补证。')
        scheduled_wait = action == 'wait' and (
            kind != 'verification_evidence' or decision.get('prerequisite')
            or decision.get('wait_for') in {'dispatch_inputs', 'check_environment', 'field_receipt'})
        saved = self._referee_decision or {}
        if (saved.get('id'), saved.get('incident'), saved.get('decision_key')) == (ticket['id'], kind, ticket['key']):
            journal.update(ticket['id'], 'applied')
            if scheduled_wait:
                self._apply_referee_wait(decision, context)
                return ''
            return action
        if action in referee.LOCAL_CHECK_ACTIONS:
            additions = self._referee_check_additions(candidate, decision, kind)
            if kind == 'planning':
                self.requirements_review = self._approved_brief_for_candidate_review()
            self._save_supplemental_checks(candidate, additions)
            candidate.watcher_result['referee_route'] = {'action': action, 'id': ticket['id'], 'tree': tree}
            self.reviewer_session_id = ''
        elif action == 'dispatch_evidence':
            if kind not in {'verification_evidence', 'browser_evidence'}:
                raise ValueError('执行合约须引用当前待补证的交接项。')
            self._apply_executor_contract(candidate, ticket)
            if kind == 'browser_evidence':
                self._stop = True
                self._stop_reason = f'派单 {context["task"]["id"]} 已登记裁判补验合约，等待执行回执后续审。'
        elif action == 'queue_evolution':
            if kind != 'stopped_incident':
                raise ValueError('自我改进须来自已登记的异常停点。')
            issue = stop_incident.evolution_issue(context['stopped_incident'])
            write_json(self.run_dir / f'evolution-incident-{issue["incident"]}.json', issue, durable=True)
            self._stop = True
            self._stop_reason = 'Auto Monitor 异常已登记为进化输入，保留原任务检查点。'
        elif scheduled_wait:
            self._apply_referee_wait(decision, context)
        elif action != 'wait':
            errors = self._close_delivered_sessions()
            if errors:
                raise RecoveryError('Referee recovery cannot close previous agents: ' + '; '.join(errors))
            self.worker_session_id = self.reviewer_session_id = ''
            self._drop_worker_session = True
            self._referee_replan = action == 'replan'
            if candidate is not None:
                candidate.watcher_result['referee_route'] = {'action': action, 'id': ticket['id'], 'tree': tree}
                if kind == 'browser_evidence':
                    fallback = field_handoff.pending_fallback(field_handoff.read(self.run_dir))
                    if fallback:
                        candidate.watcher_result['referee_route']['fallback_key'] = fallback['key']
        self._referee_decision = {**decision, 'id': ticket['id'], 'cycle': context['cycle'],
                                  'incident': kind, 'decision_key': ticket['key'], 'task_id': (context['task'] or {}).get('id', '')}
        if action == 'replan' and context.get('candidate_conflict'):
            self._referee_decision['candidate_conflict'] = context['candidate_conflict']
        if action in referee.HANDOFF_ROLES:
            role = referee.HANDOFF_ROLES[action]
            self._referee_decision['handoff'] = {
                'role': role, 'round': self._next_round if role == 'worker' else candidate.index, 'tree': tree,
                'task_digest': candidate_checks.digest(context['task']), 'revision': context['revision'],
                'checks_digest': candidate_checks.digest([context['checks'], self.config.check_source_aliases]),
            }
        if action in referee.LOCAL_CHECK_ACTIONS and self._referee_replan:
            self._deferred_replan = self._replan_binding(context['task'], self.directions.messages())
        self._write_state(records, 'running', 0, '', tree)
        journal.update(ticket['id'], 'applied')
        self._event('referee_decision', decision_id=ticket['id'], action=action,
                    summary=decision['summary'], output_file=ticket['output_file'])
        return '' if action == 'wait' else action

    def _referee_wait_correction(self, decision, context, options, candidate):
        if decision['action'] != 'wait' or decision.get('wait_for', 'operator') != 'operator':
            return ''
        if options.get('items'):
            return '当前交接有获准的执行能力，须选用 dispatch_evidence 并逐项绑定后再等待回执。'
        if context['kind'] in {'browser_evidence', 'verification_evidence', 'planning', 'stopped_incident'}:
            if 'field_receipt' in self._referee_wait_conditions(context, candidate):
                return '已存在获准的现场执行路径，请使用 field_receipt 等待同一候选的回执。'
        if context.get('candidate_conflict'):
            return '当前只读派单的旧编号已绑定另一工作树。请安排核对原保存树，或以新编号提交同一范围的复验方案。'
        if context['kind'] in {'planning', 'stopped_incident'} and candidate:
            options = self._git_tree_check_options(candidate)
            for check_id, spec in options.get('checks', {}).items():
                bases = options['bases'] if spec.get('requires_base') else ['']
                for tree in options['git_trees']:
                    for base in bases:
                        request = {'check_id': check_id, 'git_tree': tree, 'base': base}
                        proposed = {'action': 'run_git_tree_checks', 'git_tree_checks': [request]}
                        try:
                            self._referee_check_additions(candidate, proposed, context['kind'])
                        except ValueError:
                            continue
                        return '保存候选有可执行的登记检查，请先使用 run_git_tree_checks 生成正式回执。'
        if 'prerequisite' in decision and decision['prerequisite'] is None:
            return '请明确等待的责任方、所需证据，以及可检测的恢复条件。'
        prerequisite = decision.get('prerequisite') or {}
        ident = prerequisite.get('task_id')
        if ident and (ident != (context['task'] or {}).get('id') and ident not in context.get('pending_assignments', {})):
            return '等待的派单编号须对应当前派单或已批准的待验派单。'
        return ''

    def _apply_referee_archive(self, journal, ticket, archive, records, candidate):
        from auto_monitor import field_handoff

        decision = ticket['decision']
        if ticket['archive'] != archive:
            raise ValueError('归档请求已发生变化。')
        action = decision['action']
        if action == 'archive_checks':
            with self.directions.lock():
                self._process_control(active=True)
                if self._stop:
                    return ''
                if (self._unplanned_directions() or self._pending_directions()
                        or self._business_head_changed()
                        or workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != candidate.tree):
                    raise ValueError('候选或任务要求已变化，须重新核对归档。')
                state = self.directions.read('state.json', 32 * 1024 * 1024)
                handoff = field_handoff.read(self.run_dir)
                if handoff.get('revision') != archive['revision']:
                    raise ValueError('交接待办已更新。')
                field_handoff.archive_checks(self.run_dir, state, handoff, archive['item'],
                                             candidate.watcher_result['candidate_checks'])
        elif action != 'wait':
            raise ValueError('该裁判决策无法处理管理端归档。')
        self._referee_decision = {**decision, 'id': ticket['id'], 'cycle': len(self.requirement_cycles) + 1,
                                  'incident': 'field_archive', 'task_id': archive['binding']['task_id']}
        self._write_state(records, 'running', 0, '', candidate.tree)
        journal.update(ticket['id'], 'applied')
        self._event('referee_decision', decision_id=ticket['id'], action=action,
                    summary=decision['summary'], output_file=ticket['output_file'])
        return 'archive_checks' if action == 'archive_checks' else ''
