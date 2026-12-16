"""Build role input catalogs and persist assignment and requirement transitions.

Commands are passed to Worker and independently executed by the coordinator.
"""
from auto_monitor import function_gate


class ProtocolSupport:
    def _acceptance_commands(self, final, module_ids, function_commands=None, *, task=None):
        commands = list(self.config.checks) if final else []
        ids = set(module_ids)
        if final:
            ids.update(key for key,item in self.modules.items.items() if item['status']=='accepted')
        commands.extend(self.modules.checks_for(ids))
        if self._function_gate:
            commands.extend(self._local_test_commands(self._local_test_paths))
            task = task or self.function_tasks.current
            if task:
                commands.extend(self._local_test_commands(task.get('test_files', [])))
        return list(dict.fromkeys(commands if function_commands is None else function_commands))


    def _assignment_check_commands(self, task):
        final = task['delivery_scope'] == 'requirement'
        modules = [task['module_id']]
        catalog = self._function_check_catalog(task)
        selected = [catalog[key] for key in task.get('check_ids', []) if key in catalog]
        if task['delivery_scope'] != 'function' or task.get('kind') == 'verification':
            fixed = self._acceptance_commands(final, modules, task=task)
        else:
            fixed = []
        if final:
            return fixed
        if task['delivery_scope'] != 'function':
            return list(dict.fromkeys([*selected, *fixed]))
        return list(dict.fromkeys([*selected,
                                    *self._local_test_commands(task['test_files']), *fixed]))


    def _local_test_commands(self, paths):
        from auto_monitor.local_tests import command
        return list(dict.fromkeys(value for name in paths
                                 if (value := command(self.config.cwd, name)) is not None))


    def _function_check_catalog(self, task):
        return function_gate.catalog(self.config.checks, self.modules.items, task['module_id'],
                                     root=self.config.cwd, task=task, regressions=self._local_test_paths)


    def _record_assignment(self, task):
        fields = ({'task_kind': 'integration', 'targets': task['targets'], 'integration_scope': task['integration_scope']}
                  if task.get('kind') == 'integration' else {'file': task['file'], 'symbol': task['symbol']})
        if task.get('kind') == 'verification':
            fields['task_kind'] = 'verification'
        if task.get('edit_files'):
            fields['edit_files'] = task['edit_files']
        self._event('function_assigned', task_id=task['id'], **fields)


    def _requirement_queue_state(self):
        return {'requirement_cycles': self.requirement_cycles,
                'active_queued_requirement': self.active_queued_requirement, 'status': 'running'}


    def _save_requirement_handoff(self, records, review, review_record, next_queued):
        handoff = {
            'cycle': len(self.requirement_cycles) + 1,
            'round': review_record.index if review_record is not None else next((record.index for record in reversed(records) if record.role == 'reviewer'), 0),
            'tree': self._delivery_tree,
            'commit': (self.git_history.last_business_commit or {}).get('commit', '') if self.git_history else '',
            'ref': (self.git_history.business_head or {}).get('ref', '') if getattr(self.git_history, 'business_commits', False) else (self.git_history.ref if self.git_history else ''),
            'summary': review.summary,
            'evidence': list(review.evidence[:4]),
            'acceptance': self.config.acceptance,
            'modules': self.modules.export(),
        }
        if review_record is not None:
            approval = review_record.watcher_result.get('candidate_approval', {})
            if approval.get('checks_digest'):
                handoff['checks_digest'] = approval['checks_digest']
        if self.active_queued_requirement or next_queued:
            handoff['queued_requirement'] = self.active_queued_requirement
            handoff['next_queued_requirement'] = next_queued['id'] if next_queued else None
        self.requirement_cycles.append({
            'index': handoff['cycle'],
            'status': 'committed',
            'requirements_review': self.requirements_review,
            'handoff': handoff,
        })
        self._event('requirement_follow_up', cycle=handoff['cycle'], tree=self._delivery_tree, commit=handoff['commit'])
        self.requirements_review = {}
        self.function_plan = None
        self._referee_decision = None
        self._referee_replan = False
        self.active_queued_requirement = ({key: next_queued[key] for key in ('id', 'text', 'at')}
                                          if next_queued else None)
        self.worker_session_id = ''
        self.reviewer_session_id = ''
        self._active_reviewer_id = ''
        self._drop_worker_session = False
        self._audit_feedback = None
        self._review_feedback = None
        self._write_state(records, 'running', 0, '', self._delivery_tree)

