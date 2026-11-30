"""Keep review findings separate from acceptance and the live dispatch queue."""

import json

from auto_monitor import assignment_delivery, candidate_checks, function_gate, function_plan, function_tasks, plan_changes
from auto_monitor.directions import now
from auto_monitor.redaction import safe
from auto_monitor.supervisor_models import RecoveryError
from auto_monitor.workspace import workspace_fingerprint


FINAL_CHANGE_KINDS = {'coverage_gap', 'evidence_gap'}


class PlanChanges:
    def _review_plan_change_prompt(self, task):
        return (
            '正常返工继续用 repair_steps。只对后续计划提出有依据的增量变更，在 plan_changes 填写，'
            '无变更填空数组。不得删改已验收派单、固定检查或现有验收条目。'
            '每项填写 base_revision、summary、criterion_id、source_id、quote、affected_task_ids、'
            'assignment 和 prerequisite_id。coverage_gap 须逐字引用用户原文并提交一项新增派单。'
            'evidence_gap 用只读派单补证，并关联已有验收条目；例如只有工作区日志时，补采实际发布树证据。'
            'dependency 用 prerequisite_id 指定现有前置，涉及当前派单则由裁判处理。'
            'scope_change 记录需要用户确认的新增范围，assignment 填 null。其余不适用字段填空字符串、空数组或 null。'
            '执行中发现的真实遗漏如果不影响本派单和当前交付，使用 discovered_requirement 追加到需求队列尾部。'
            '填写用户原文引用、正式检查日志 evidence_log、日志中逐字可核对的 observed 和可验证的 expected，assignment 填 null。'
            '仍影响本派单验收或最终交付的缺陷及证据缺口按原验收条件处理。'
            '被审派单和补充提案分别判定。当前已满足验收标准时，可在接受当前派单的同时提交后续提案。'
            '终验提出的需求漏项与补证必须完成后才能交付。'
            '修正被拒的补项时保留原 kind 和 summary，并保留原来有效的 criterion_id。\n'
            + json.dumps({'binding': self._plan_input_binding(task),
                'sources': self._coverage_sources(self.directions.messages()),
                'planned': [row['id'] for row in (self.function_plan or {}).get('tasks', [])],
                'unresolved_final_changes': self._unresolved_final_changes()[-plan_changes.MAX_PROPOSALS:]},
                ensure_ascii=False)
        )

    def _plan_input_binding(self, task):
        approved = set(self._dispatch_directions)
        messages = [row for row in self.directions.messages() if row['id'] in approved]
        revision = self.directions.revision(self.config.requirement, messages)['sha256']
        if self.active_queued_requirement:
            revision = candidate_checks.digest([revision, self.active_queued_requirement])
        return {'plan_revision': plan_changes.plan_revision(self.function_plan),
                'requirement_revision': revision,
                'task_digest': candidate_checks.digest(task)}

    def _record_plan_changes(self, worker, reviewer):
        task = self.function_tasks.current
        if not self.config.full_function_plan or not self.function_plan or not task:
            reviewer.watcher_result['plan_change_notice'] = '完整派单计划就绪后才可提出队列变更。'
            return
        if (reviewer.verdict.task_id != task['id'] or self._pending_directions() or self._unplanned_directions()
                or self._business_head_changed()
                or workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != worker.tree):
            return
        binding = self._plan_input_binding(task)
        criteria = function_gate.known_criteria(self.modules.items, self.requirements_review)
        directions = self.directions.messages()
        sources = self._coverage_sources(directions)
        seen = {row['id'] for row in self._plan_changes}
        recorded = []
        for proposal in reviewer.verdict.plan_changes:
            ident = candidate_checks.digest([self.function_plan['cycle'], task['id'], proposal])
            if ident in seen:
                continue
            required = (task['delivery_scope'] == 'requirement'
                        and proposal['kind'] in FINAL_CHANGE_KINDS)
            reason = ''
            try:
                if proposal['base_revision'] != binding['plan_revision']:
                    raise ValueError('提案引用的计划版本已变化。')
                status = plan_changes.validate(proposal, plan=self.function_plan,
                    ledger=self.function_tasks, criteria=criteria, sources=sources)
                if status == 'queued':
                    self._queue_discovered_requirement(worker, reviewer, task, proposal, directions)
                    reason = '已在需求队列尾部登记，待当前需求验收后领取。'
                if proposal['kind'] == 'dependency' and task['id'] in proposal['affected_task_ids']:
                    if reviewer.verdict.task_status == 'accepted':
                        raise ValueError('已通过验收的当前派单不能追加未完成的前置依赖。')
                    status = 'needs_referee'
            except ValueError as exc:
                status, reason = 'rejected', str(exc)
            if len(self._plan_changes) >= plan_changes.MAX_HISTORY:
                unresolved = {row['id'] for row in self._unresolved_final_changes()}
                removable = next((i for i, row in enumerate(self._plan_changes)
                                  if row['status'] in {'rejected', 'stale'} and row['id'] not in unresolved), None)
                if removable is None:
                    if required:
                        raise RecoveryError('需求变更记录已满，须保留并处理终验缺项后才能交付。')
                    reviewer.watcher_result['plan_change_notice'] = '计划变更记录已达上限，原计划继续保留。'
                    continue
                self._plan_changes.pop(removable)
            row = {'id': ident, 'cycle': self.function_plan['cycle'], 'source_task_id': task['id'],
                   'round': reviewer.index, 'tree': worker.tree, 'binding': binding, 'proposal': proposal,
                   'status': status, 'reason': reason, 'at': now()}
            if required:
                row['required_for_final'] = True
            self._plan_changes.append(row)
            seen.add(ident)
            recorded.append(ident)
            self._event('plan_change_recorded', change=ident, task_id=task['id'], status=status, reason=reason)
        if recorded:
            reviewer.watcher_result['plan_changes'] = recorded

    def _queue_discovered_requirement(self, worker, reviewer, task, proposal, directions):
        if (reviewer.verdict.task_status != 'accepted' or task['id'] in proposal['affected_task_ids']
                or any(row['delivery_scope'] == 'requirement' and row['id'] in proposal['affected_task_ids']
                       for row in self.function_plan['tasks'])):
            raise ValueError('影响当前交付的缺项须留在当前派单处理。')
        affected = set(proposal['affected_task_ids'])
        related = [task, *(row for row in self.function_plan['tasks'] if row['id'] in affected),
                   *(row['task'] for row in self.function_tasks.accepted if row['task']['id'] in affected)]
        if not any(proposal['criterion_id'] in row['criterion_ids'] for row in related):
            raise ValueError('追加发现须关联本轮或受影响派单的验收条目。')
        receipt = worker.watcher_result.get('candidate_checks') or {}
        log = proposal['evidence_log']
        context = self._candidate_check_context(worker)
        if not receipt.get('passed') or log not in (receipt.get('logs') or {}) or not candidate_checks.valid(receipt, self.run_dir, context):
            raise ValueError('追加发现必须引用当前候选的正式检查回执。')
        try:
            contents = candidate_checks.verified_log(self.run_dir / log, receipt['logs'][log]).decode(errors='replace')
        except (OSError, EOFError) as exc:
            raise ValueError('追加发现引用的正式检查日志无法读取。') from exc
        if proposal['observed'] not in '\n'.join(contents.splitlines()[2:]):
            raise ValueError('实际现象须逐字引用正式检查输出。')
        item = self.requirement_queue.append_discovery(criterion=proposal['criterion_id'], summary=proposal['summary'],
            quote=proposal['quote'], observation=proposal['observed'], validation=proposal['expected'],
            log=log, directions=directions)
        self._event('discovered_requirement_queued', task_id=task['id'], requirement_id=item['id'], log=log)

    def _stage_plan_changes(self, ledger, task, *, defer_final=False):
        if not self.config.full_function_plan or not self.function_plan:
            return self.function_plan, {}
        binding = self._plan_input_binding(task)
        active = [row for row in self._plan_changes if row['status'] == 'pending'
                  and row['cycle'] == self.function_plan['cycle'] and row['source_task_id'] == task['id']]
        if not active:
            return self.function_plan, {}
        backlog = function_plan.waiting(self.function_plan, ledger)
        plan = self.function_plan
        updates = {}
        for row in active:
            proposal = row['proposal']
            if row['binding'] != binding:
                updates[row['id']] = ('stale', '需求或计划版本已变化，请重新核对该提案。')
                continue
            if not backlog or defer_final and proposal['kind'] == 'dependency':
                continue
            try:
                changed = plan_changes.change_backlog(backlog, ledger, proposal,
                    source_task_id=task['id'], final_task_id=task['id'] if defer_final else None)
                if changed is None:
                    updates[row['id']] = ('needs_referee', '该前置依赖需要调整派单顺序。')
                    continue
                if changed == backlog:
                    updates[row['id']] = ('applied', '原计划已包含这项依赖。')
                    continue
                local = [*self._local_test_paths, *(name for entry in ledger.accepted if 'external_delivery' not in entry
                                                   for name in entry['task'].get('test_files', []))]
                remote = [name for entry in ledger.accepted if 'external_delivery' in entry
                          for name in entry['task'].get('test_files', [])]
                plan_changes.retain_regression_paths(backlog, changed, local, remote,
                                                     is_remote=self._assignment_repository_conflict)
                proposed = self._validate_complete_function_plan(changed, ledger, self.modules.items,
                                                                 self.requirements_review)
                if self._function_gate and proposed['tasks'][0] != backlog[0]:
                    ready = function_tasks.FunctionTasks(ledger.export())
                    ready.assign(proposed['tasks'][0], self.modules.items)
                    self._validate_function_plan(ready, self.modules.items, self.requirements_review, provisional=task)
                    self._validate_new_assignment_tests(ready.current)
                addition = proposal['assignment']
                if self._function_gate and addition and proposed['tasks'][0]['id'] != addition['id']:
                    self._validate_delayed_supplement(proposed['tasks'], addition['id'])
                plan = proposed
                backlog = proposed['tasks']
            except ValueError as exc:
                updates[row['id']] = ('rejected', str(exc)[:2000])
            else:
                updates[row['id']] = ('applied', '')
        return plan, updates

    def _validate_delayed_supplement(self, tasks, ident):
        # A preceding implementation may prepare a target that does not exist yet.
        prepared = set()
        for item in tasks:
            if item['id'] == ident:
                files = {name for name, _ in function_tasks.targets(item)}
                if item.get('kind') == 'verification' and not files & prepared:
                    function_gate.verify_read_only_target(self.config.cwd, item)
                return
            if item.get('kind') != 'verification':
                prepared.update(function_tasks.writable_files(item))

    def _commit_plan_changes(self, plan, updates):
        self.function_plan = plan
        revision = plan_changes.plan_revision(plan)
        for row in self._plan_changes:
            if row['id'] in updates:
                row['status'], row['reason'] = updates[row['id']]
                row['result_revision'] = revision
                self._event('plan_change_processed', change=row['id'], status=row['status'], revision=revision)

    def _unresolved_final_changes(self):
        cycle = len(self.requirement_cycles) + 1
        accepted = {row['task']['id']: row for row in self.function_tasks.accepted}
        final_ids = {task['id'] for task in (self.function_plan or {}).get('tasks', [])
                     if task['delivery_scope'] == 'requirement'}
        criteria = function_gate.known_criteria(self.modules.items, self.requirements_review)
        pending = []
        resolved = {}
        for row in self._plan_changes:
            proposal = row['proposal']
            required = row.get('required_for_final',
                               row['source_task_id'] in final_ids and proposal['kind'] in FINAL_CHANGE_KINDS)
            if row['cycle'] != cycle or not required:
                continue
            key = (proposal['kind'], proposal['summary'], proposal['criterion_id'])
            assignment = proposal.get('assignment') or {}
            ident = assignment.get('id')
            accepted_row = accepted.get(ident, {}) if isinstance(ident, str) else {}
            addition = accepted_row.get('task', {})
            if (proposal['criterion_id'] in addition.get('criterion_ids', [])
                    and (row['status'] == 'applied'
                         or row['status'] == 'needs_referee' and assignment_delivery.same_contract(assignment, addition))):
                resolved[key] = max(resolved.get(key, 0), accepted_row['round'])
            else:
                pending.append((key, row))
        return [row for key, row in pending
                if row['status'] not in {'rejected', 'stale'} or not any(
                    completed_round > row['round'] and (completed == key
                        or key[2] not in criteria and completed[:2] == key[:2])
                    for completed, completed_round in resolved.items())]

    def _defer_final_for_plan_changes(self, task, records, worker, reviewer):
        if task['delivery_scope'] != 'requirement':
            return False, []
        if (self._verification_only() and not self.requirements_review.get('limited_dispatch')
                and not self._deferred_replan_applies() and not self._pending_directions()
                and not self._unplanned_directions()):
            ledger = function_tasks.FunctionTasks(self.function_tasks.export())
            ledger.current = None
            plan, updates = self._stage_plan_changes(ledger, task, defer_final=True)
            if plan != self.function_plan:
                ledger.assign(plan['tasks'][0], self.modules.items)
                self.function_tasks = ledger
                self._commit_plan_changes(plan, updates)
                self._drop_worker_session = True
                reviewer.watcher_result['plan_change_notice'] = '已登记原需求缺项，补项验收后继续终验。'
                self._record_assignment(ledger.current)
                self._write_state(records, 'running', 0, '', worker.tree)
                return True, []
            self._commit_plan_changes(plan, updates)
        return False, [row['proposal']['summary'] + '。' + (row['reason'] or '须先验收对应补项。')
                       for row in self._unresolved_final_changes()]

    def _plan_dependency_blocker(self, task):
        if not task or not self.function_plan:
            return ''
        accepted = {item['task']['id'] for item in self.function_tasks.accepted}
        for row in getattr(self, '_plan_changes', ()):
            proposal = row['proposal']
            if (row['status'] != 'needs_referee' or row['cycle'] != self.function_plan['cycle']
                    or task['id'] not in proposal['affected_task_ids']):
                continue
            if proposal['prerequisite_id'] in task['depends_on'] or proposal['prerequisite_id'] in accepted:
                row['status'], row['reason'] = 'applied', '该前置已验收或已登记到后续计划。'
                row['result_revision'] = plan_changes.plan_revision(self.function_plan)
                continue
            return f'派单 {task["id"]} 的前置依赖需要裁判核对。{proposal["summary"]}'
        return ''

    def _final_implementation_plan_blocker(self, task):
        if (not self.function_plan or task['delivery_scope'] != 'requirement' or self._verification_only()):
            return ''
        binding = self._plan_input_binding(task)
        for row in self._plan_changes:
            if (row['status'] == 'pending' and row['source_task_id'] == task['id']
                    and row['binding'] == binding and row['proposal']['kind'] in FINAL_CHANGE_KINDS):
                row['status'] = 'needs_referee'
                row['reason'] = '当前终验含待发布代码，须保留候选并先安排补项。'
                return row['reason'] + row['proposal']['summary']
            if (row['status'] == 'needs_referee' and row['source_task_id'] == task['id']
                    and row['binding'] == binding and row['proposal']['kind'] in FINAL_CHANGE_KINDS):
                return row['reason'] + row['proposal']['summary']
        return ''

    def _preserve_planned_follow_ups(self, plan, ledger):
        if not plan or not self.function_plan or self._unplanned_directions():
            return
        accepted = {row['task']['id'] for row in ledger.accepted}
        tasks = {row['id']: row for row in plan['tasks']}
        previous = {row['id']: row for row in self.function_plan['tasks']}
        for row in self._plan_changes:
            if row['status'] != 'applied' or row['cycle'] != plan['cycle']:
                continue
            proposal = row['proposal']
            addition = (proposal['assignment'] or {}).get('id')
            if not addition or addition in accepted or addition not in previous:
                continue
            saved = previous[addition]
            current = tasks.get(addition, {})
            if (not current or function_tasks.identity(current) != function_tasks.identity(saved)
                    or not set(saved['criterion_ids']) <= set(current['criterion_ids'])
                    or not set(saved['verification']) <= set(current['verification'])):
                raise ValueError(f'后续计划须保留已登记但尚未验收的补项 {addition}。')
            for ident in proposal['affected_task_ids']:
                if ident in tasks and addition in previous.get(ident, {}).get('depends_on', []):
                    if addition not in tasks[ident]['depends_on']:
                        raise ValueError(f'后续计划须保留 {ident} 对补项 {addition} 的依赖。')
            if addition not in plan['tasks'][-1]['depends_on']:
                raise ValueError(f'最终验收须等待已登记的补项 {addition}。')

    def _merge_planned_follow_ups(self, assignment, backlog, cycle):
        if (not self.function_plan or self.function_plan['cycle'] != cycle
                or not isinstance(backlog, list) or not backlog or not isinstance(assignment, dict)
                or backlog[0] != assignment):
            return assignment, backlog
        accepted = {row['task']['id'] for row in self.function_tasks.accepted}
        saved = [task for task in self.function_plan['tasks'] if task['id'] not in accepted]
        registered = {task['id'] for task in saved} & {
            (row['proposal']['assignment'] or {}).get('id') for row in self._plan_changes
            if row['cycle'] == cycle and row['status'] == 'applied'}
        if not registered:
            return assignment, backlog
        proposed = [function_tasks.validate(task) for task in backlog]
        proposed_ids = {task['id'] for task in proposed}
        if len(proposed_ids) != len(proposed):
            raise ValueError('剩余派单重复使用编号，无法恢复已登记补项。')
        current = self.function_tasks.current
        if (current and current['id'] in registered - proposed_ids
                and self._amended_verification_replacement(assignment, backlog)):
            registered.remove(current['id'])
        if not registered:
            return assignment, backlog
        revised, retained = plan_changes.merge_registered_follow_ups(saved, proposed, accepted, registered)
        local = [*self._local_test_paths, *(name for row in self.function_tasks.accepted if 'external_delivery' not in row
                                           for name in row['task'].get('test_files', []))]
        remote = [name for row in self.function_tasks.accepted if 'external_delivery' in row
                  for name in row['task'].get('test_files', [])]
        revised_ids = {task['id'] for task in revised}
        plan_changes.retain_regression_paths(saved, revised, local, remote,
            is_remote=self._assignment_repository_conflict, only=retained)
        plan_changes.retain_regression_paths(proposed, revised, local, remote,
            is_remote=self._assignment_repository_conflict, only=revised_ids - retained)
        return revised[0], revised

    def _plan_change_context(self):
        active = {row['id']: row for row in self._unresolved_final_changes()}
        active.update((row['id'], row) for row in self._plan_changes
                      if row['status'] == 'needs_referee' and row['proposal']['kind'] == 'dependency')
        if not active:
            return ''
        return ('\n以下是待处理的终验补项和依赖变更。只调整受影响项，保留已验收记录及仍需执行的检查。\n'
                + json.dumps(safe(list(active.values())[-8:]), ensure_ascii=False))
