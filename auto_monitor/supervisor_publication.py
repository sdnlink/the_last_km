"""Keep publication input recovery and automatic lifecycle continuation."""
import json

from auto_monitor.approved_history import ApprovedHistory
from auto_monitor.workspace import file_snapshot, snapshot_fingerprint
from auto_monitor.storage import write_json
from auto_monitor.supervisor_models import RecoveryError
from auto_monitor import recovery_wait


class Publication:

    def _prepare_lifecycle_recovery(self, status, summary):
        if self._stop_requested:
            return
        condition = ''
        if status == 'recovery_failed' and getattr(self, '_session_cleanup_failed', False):
            condition = 'session_cleanup'
        elif status == 'action_required' and getattr(self, '_project_dependency_wait', False):
            condition = 'project_dependencies'
        elif status == 'budget_exceeded' and getattr(self, '_quota_exceeded', '') == 'agent_state_bytes':
            condition = 'agent_storage'
        elif status == 'budget_exceeded' and getattr(self, '_space_exceeded', False):
            condition = 'run_storage'
        elif status == 'action_required' and getattr(self, '_model_transport_wait', False):
            condition = 'model_transport'
        elif status == 'action_required' and getattr(self, '_main_merge_wait', False):
            condition = 'main_merge'
        if condition:
            recovery_wait.schedule(self.run_dir, condition, 'resume', detail=summary, terminal_status=status)

    def _schedule_lifecycle_recovery(self, status, summary):
        recovery_wait.seal(self.run_dir, status, summary)


    def _adopt_lifecycle_recovery(self):
        recovery_wait.adopted(self.run_dir)


    def _business_head_changed(self):
        return (isinstance(self.git_history, ApprovedHistory)
                and self.git_history.business_commits
                and self.git_history._business_identity() != self.git_history.business_head)


    def _sync_business_head(self, records):
        if self.project:
            self.project.sync()
        history = self.git_history
        if not isinstance(history, ApprovedHistory) or not history.business_commits:
            return False
        history.reconcile_business_head()
        if history.business_update_count < self._business_update_count:
            raise RecoveryError('Business input history is behind the monitor checkpoint')
        if history.business_update_count == self._business_update_count:
            return False
        from auto_monitor.business_recovery import update_baseline
        before = self._business_input.get('after') or history.business_updates[0]['before']
        current = file_snapshot(self.config.cwd, ignore_dir=self.run_dir)
        baseline = update_baseline(history, self.quality, before, current)
        self._baseline_saved &= baseline == self._baseline_files
        self._baseline_files = baseline
        self.quality.baseline = baseline
        self.quality.bind_checks(self.config.cwd, [*self.config.checks, *self.modules.checks_for(set(self.modules.items))])
        errors = self._close_delivered_sessions()
        if errors:
            raise RecoveryError('Business input changed, but previous sessions could not close: ' + '; '.join(errors))
        identity = 'business:' + history.business_head['commit']
        invalidated = self.modules.invalidate(identity)
        reopened = self.audit.invalidate(identity)
        self.quality.state['checks'] = {}
        self._delivery_tree = ''
        self._final_check_receipt = None
        self.worker_session_id = self.reviewer_session_id = self._active_reviewer_id = ''
        self._drop_worker_session = True
        self._impact_snapshot = current
        self._worker_seconds_since_review = 0.0
        self._business_update_count = history.business_update_count
        self._business_input = {'before': before, 'after': dict(history.business_head), 'count': self._business_update_count}
        if self.project:
            self._project_replan = True
        self._recovery_count += 1
        self._no_progress = 0
        self._recovery_note = (
            'Business HEAD changed from ' + (before.get('commit') or '(unborn)') + ' to '
            + history.business_head['commit'] + '. Continue the original requirement on the current source. '
            'Preserve existing work and open AUD IDs. Prior completion, review and check results need revalidation. '
            'Inspect the external commit delta, complete remaining modules, rerun checks and obtain a fresh read-only review. '
            'Committed acceptance assets are the new input; do not weaken uncommitted test assertions.')
        (self.run_dir / 'approval-ready.json').unlink(missing_ok=True)
        for name in ('acceptance-results.json', 'requirement-coverage.json'):
            path = self.run_dir / name
            if path.is_file() and not path.is_symlink():
                value = json.loads(path.read_text(encoding='utf-8'))
                value.update(invalidated=True, invalidated_reason='Business HEAD changed; revalidation required', complete=False)
                write_json(path, value, durable=True)
        self._event('business_head_adopted', **self._business_input, modules=invalidated, reopened_issues=reopened)
        self.log('Business HEAD changed; automatically continuing on ' + history.business_head['commit'][:12]
                 + ' with fresh implementation, review and acceptance checks')
        self._write_state(records, 'running', 0, '', snapshot_fingerprint(self.config.cwd, current))
        return True
