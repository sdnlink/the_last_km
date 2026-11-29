"""Keep review findings separate from acceptance and the live dispatch queue."""

import json

from auto_moniter import candidate_checks, function_gate, function_plan, function_tasks, plan_changes
from auto_moniter.directions import now
from auto_moniter.redaction import safe
from auto_moniter.workspace import workspace_fingerprint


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
            '被审派单和补充提案分别判定。当前已满足验收标准时，可在接受当前派单的同时提交后续提案。'
            '如补项是终验必需条件，须在验收前提交。\n'
            + json.dumps({'binding': self._plan_input_binding(task),
                'sources': self._coverage_sources(self.directions.messages()),
                'planned': [row['id'] for row in (self.function_plan or {}).get('tasks', [])]},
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
        sources = self._coverage_sources(self.directions.messages())
        seen = {row['id'] for row in self._plan_changes}
        recorded = []
        for proposal in reviewer.verdict.plan_changes:
            ident = candidate_checks.digest([self.function_plan['cycle'], task['id'], proposal])
            if ident in seen:
                continue
            reason = ''
            try:
                if proposal['base_revision'] != binding['plan_revision']:
                    raise ValueError('提案引用的计划版本已变化。')
                status = plan_changes.validate(proposal, plan=self.function_plan,
                    ledger=self.function_tasks, criteria=criteria, sources=sources)
                if proposal['kind'] == 'dependency' and task['id'] in proposal['affected_task_ids']:
                    if reviewer.verdict.task_status == 'accepted':
                        raise ValueError('已通过验收的当前派单不能追加未完成的前置依赖。')
                    status = 'needs_referee'
            except ValueError as exc:
                status, reason = 'rejected', str(exc)
            if len(self._plan_changes) >= plan_changes.MAX_HISTORY:
                removable = next((i for i, row in enumerate(self._plan_changes)
                                  if row['status'] in {'rejected', 'stale'}), None)
                if removable is None:
                    reviewer.watcher_result['plan_change_notice'] = '计划变更记录已达上限，原计划继续保留。'
                    break
                self._plan_changes.pop(removable)
            row = {'id': ident, 'cycle': self.function_plan['cycle'], 'source_task_id': task['id'],
                   'round': reviewer.index, 'tree': worker.tree, 'binding': binding, 'proposal': proposal,
                   'status': status, 'reason': reason, 'at': now()}
            self._plan_changes.append(row)
            seen.add(ident)
            recorded.append(ident)
            self._event('plan_change_recorded', change=ident, task_id=task['id'], status=status, reason=reason)
        if recorded:
            reviewer.watcher_result['plan_changes'] = recorded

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
                plan = self._validate_complete_function_plan(changed, ledger, self.modules.items,
                                                              self.requirements_review)
                backlog = plan['tasks']
            except ValueError as exc:
                updates[row['id']] = ('rejected', str(exc)[:2000])
            else:
                updates[row['id']] = ('applied', '')
        return plan, updates

    def _commit_plan_changes(self, plan, updates):
        self.function_plan = plan
        revision = plan_changes.plan_revision(plan)
        for row in self._plan_changes:
            if row['id'] in updates:
                row['status'], row['reason'] = updates[row['id']]
                row['result_revision'] = revision
                self._event('plan_change_processed', change=row['id'], status=row['status'], revision=revision)

    def _defer_final_for_plan_changes(self, task, records, worker, reviewer):
        if (not self._verification_only() or task['delivery_scope'] != 'requirement'
                or self.requirements_review.get('limited_dispatch') or self._deferred_replan_applies()
                or self._pending_directions() or self._unplanned_directions()):
            return False
        ledger = function_tasks.FunctionTasks(self.function_tasks.export())
        ledger.current = None
        plan, updates = self._stage_plan_changes(ledger, task, defer_final=True)
        if plan == self.function_plan:
            self._commit_plan_changes(plan, updates)
            return False
        ledger.assign(plan['tasks'][0], self.modules.items)
        self._validate_function_plan(ledger, self.modules.items, self.requirements_review)
        self._validate_new_assignment_tests(ledger.current)
        self.function_tasks = ledger
        self._commit_plan_changes(plan, updates)
        self._drop_worker_session = True
        reviewer.watcher_result['plan_change_notice'] = '已登记原需求缺项，保留本轮候选，完成补项后再终验。'
        self._record_assignment(ledger.current)
        self._write_state(records, 'running', 0, '', worker.tree)
        return True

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
                    and row['binding'] == binding and row['proposal']['kind'] in {'coverage_gap', 'evidence_gap'}):
                row['status'] = 'needs_referee'
                row['reason'] = '当前终验含待发布代码，须保留候选并先安排补项。'
                return row['reason'] + row['proposal']['summary']
            if (row['status'] == 'needs_referee' and row['source_task_id'] == task['id']
                    and row['binding'] == binding and row['proposal']['kind'] in {'coverage_gap', 'evidence_gap'}):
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

    def _plan_change_context(self):
        active = [row for row in self._plan_changes if row['status'] == 'needs_referee']
        if not active:
            return ''
        return ('\n以下为待处理的依赖变更。只调整受影响项，保留已验收记录及仍需执行的检查。\n'
                + json.dumps(safe(active[-8:]), ensure_ascii=False))
