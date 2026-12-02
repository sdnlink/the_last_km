"""Run acceptance checks and bind their receipts to candidates."""

from __future__ import annotations

from pathlib import Path
import json
import re
import subprocess
import time

from auto_monitor.providers import PreparedCommand
from auto_monitor.workspace import LockError, evidence_paths, snapshot_fingerprint, workspace_fingerprint
from auto_monitor.verdict import Verdict, parse_verdict
from auto_monitor.runlog import clipped
from auto_monitor.storage import write_json
from auto_monitor.directions import now
from auto_monitor.redaction import redact, safe
from auto_monitor import candidate_checks, check_git_tree, function_tasks, test_observation, test_setup_revision
from auto_monitor.live import LiveOutput
from auto_monitor.git_history import GitHistoryError
from auto_monitor.business_recovery import BusinessHeadChanged
from auto_monitor.quality import test_asset
from auto_monitor.verification import outcome as check_outcome
from auto_monitor.approved_history import ApprovedHistory
from auto_monitor import requirements_review, requirement_context
from auto_monitor import check_environment
from auto_monitor import deployment, dispatch_inputs
from auto_monitor.supervisor_models import (
    BudgetExceeded,
    RecoveryError,
    _accepted,
    _audit_findings,
    _failure_reason,
)


class AcceptanceChecks:
    """Run acceptance checks and bind their receipts to candidates."""

    def _uses_candidate_checks(self, record):
        return (self.config.workflow == 'review-first' and not self.config.no_review
                and not record.failure and not record.interruption and not record.verdict.parse_error)

    def _review_approved(self, verdict):
        if self.config.workflow != 'review-first':
            return _accepted(verdict)
        return (verdict.status == 'done' and verdict.scope in {'module', 'requirement'}
                and not (verdict.gaps or verdict.next_actions or verdict.blockers))

    def _function_check_blocker(self, worker, reviewer, tree):
        """Bind a jointly reported blocker to the current assignment and actual failed checks."""
        task = self.function_tasks.current
        review = reviewer.verdict
        if (not self._function_gate or not task or self.config.task_type != 'code'
                or not self._uses_candidate_checks(worker) or not worker.verdict.blockers
                or worker.verdict.task_id != task['id'] or review.task_status != 'changes_required'
                or worker.tree != tree or self._pending_directions()
                or reviewer.watcher_result.get('status') != 'applied'):
            return None
        # A regular repair finding is insufficient. Both roles must identify
        # the same existing issue, and it must be the only review finding.
        findings = _audit_findings(review)
        ids = set(reviewer.watcher_result.get('reported', []))
        if len(ids) != 1 or not findings or not review.next_actions:
            return None
        issue = next(iter(ids))
        marker = re.escape(issue) + r'(?=$|[:：\s])'
        if (not all(re.match(marker, finding) for finding in findings)
                or not any(re.search(r'(?<![\w-])' + marker, blocker) for blocker in worker.verdict.blockers)):
            return None
        receipt = worker.watcher_result.get('candidate_checks')
        if not receipt:
            return None
        context = self._candidate_check_context(worker)
        if (not candidate_checks.valid(receipt, self.run_dir, context) or receipt['passed']
                or not receipt['complete'] or receipt['source_changed'] or receipt.get('scope_gaps')
                or len(receipt['checks']) != len(context['commands'])
                or [item['command'] for item in receipt['checks']] != context['commands']
                or any(item['status'] not in {'passed', 'check_failed'} for item in receipt['checks'])):
            return None
        root = self.config.cwd
        protected = self.quality.protected(root)
        # A traceback cites tests for product bugs too. Require the reviewer
        # to identify the test itself as the primary repair location.
        cited = set(evidence_paths(root, findings, ignore_dir=self.run_dir))
        repair = set(evidence_paths(root, review.next_actions[:1], ignore_dir=self.run_dir))
        if not repair or not repair <= cited:
            return None
        paths = {str(path.relative_to(root)) for path in repair
                 if test_asset(str(path.relative_to(root))) or str(path) in protected}
        if len(paths) != len(repair):
            return None
        failures = candidate_checks.failed_assertion_locations(receipt, self.run_dir, root, paths)
        if not failures:
            return None
        paths = sorted({path for _, locations in failures for path, _ in locations})
        writable = self._writable_function_tests(task)
        scopes = {path in writable for path in paths}
        if len(scopes) != 1:
            return None
        basis = {'context': {k: v for k, v in context.items() if k != 'round'},
                 'issue': issue, 'failures': failures, 'writable': True in scopes}
        return {'key': candidate_checks.digest(basis), 'task_id': task['id'], 'tree': tree,
                'issue': issue, 'paths': paths, 'writable': basis['writable'],
                'logs': [item['log'] for item in receipt['checks'] if item['status'] == 'check_failed']}

    def _check_review_blockers(self, worker, reviewer, tree):
        review = reviewer.verdict
        evidence = self._function_check_blocker(worker, reviewer, tree)
        blockers = review.blockers
        key = ''
        consecutive = True
        if evidence:
            key = 'assignment-check:' + evidence['key']
            previous = next((item for item in reversed(self._records)
                             if item.role == 'reviewer' and item.index < reviewer.index), None)
            consecutive = bool(previous and previous.index == reviewer.index - 1
                               and previous.watcher_result.get('check_blocker', {}).get('key') == evidence['key'])
            reviewer.watcher_result['check_blocker'] = evidence
            blockers = _audit_findings(review)
        if not self.quality.review_blockers(blockers, key=key, consecutive=consecutive):
            return ''
        action = 'Resolve the named external dependency, then resume; no automatic model retries.'
        summary = 'Repeated independently confirmed external dependency; work saved for dependency resolution.'
        if evidence:
            label = f"{evidence['task_id']} / {evidence['issue']}: " + ', '.join(evidence['paths'])
            if evidence['writable']:
                action = 'Repair the focused test within this assignment, preserving its behavior assertions, then resume.'
                summary = 'Repeated failure in an editable assignment test; repair remains outstanding. ' + label
            else:
                action = 'Review the proposed fixture repair with the check owner, then resume with the fixed checks.'
                summary = 'Repeated independently confirmed check failure outside the assignment; candidate preserved. ' + label
            self._event('assignment_check_blocked', round=reviewer.index, **evidence)
        write_json(self.run_dir / 'dependency-block.json', safe({'blockers': blockers,
                   'review_count': self.quality.state['blocker_count'], 'round': reviewer.index,
                   'action': action, **(evidence or {})}), durable=True)
        return summary

    def _assignment_whitespace_preflight(self):
        """Identify a fixed Git check the current assignment cannot repair."""
        task = self.function_tasks.current
        git_check = 'git diff --check'
        if (not self._function_gate or not task or self.config.task_type != 'code'
                or git_check not in self.config.checks or not isinstance(self.git_history, ApprovedHistory)
                or self.git_history.root != self.config.cwd):
            return ''
        if task['delivery_scope'] == 'function':
            catalog = self._function_check_catalog(task)
            if not any(catalog.get(key) == git_check for key in task['check_ids']):
                return ''
        excluded = [':(exclude,literal)' + name for name in function_tasks.writable_files(task)]
        command = ['git', '-c', 'core.quotePath=false', 'diff', '--no-ext-diff', '--check', '--', '.', *excluded]
        self._beat('checking fixed Git acceptance outside the assignment')
        completed = False
        try:
            result = self._run_command(PreparedCommand(command), self.config.cwd,
                                 timeout_s=min(10, self.config.check_timeout_s),
                                 should_stop=self._should_stop, detect_input_requests=False,
                                 on_child=self._remember_child, max_output_bytes=self.config.max_output_bytes)
            completed = True
        finally:
            self._forget_child(completed=completed)
        if result.exit_code != 2 or result.timed_out or result.interruption or not result.stdout.strip():
            return ''
        log = self.run_dir / 'assignment-preflight.log'
        log.write_text('Out-of-assignment Git whitespace diagnostic\n' + clipped(redact(result.stdout)),
                       encoding='utf-8')
        reason = ('Fixed Git check blocked outside assignment ' + task['id']
                  + '. Correct the reported paths or approve a repair assignment before resuming. '
                  + 'See ' + log.name + '.')
        self._event('assignment_preflight_blocked', task_id=task['id'], command=git_check,
                    log=log.name, reason=reason)
        return reason

    def _candidate_check_context(self, record, *, fixed_only=False, saved_publication_tree=None):
        task = self.function_tasks.current if self.config.function_dispatch else None
        final = task['delivery_scope'] == 'requirement' if task else record.verdict.scope == 'requirement'
        ids = [task['module_id']] if task else record.verdict.module_ids
        commands = (self._assignment_check_commands(task) if self._function_gate and task
                    else self._acceptance_commands(final, ids))
        publication = getattr(self.git_history, 'candidate', {})
        publication_tree = (publication['business_tree'] if publication.get('round') == record.index
                            and 'publication_paths' in publication else saved_publication_tree)
        previous_context = record.watcher_result.get('candidate_checks', {}).get('context', {})
        candidate_git_tree = publication.get('commit') if publication.get('round') == record.index else None
        if (not candidate_git_tree and previous_context.get('round') == record.index
                and previous_context.get('tree') == record.tree):
            # Independent successors may have advanced the live Git preview.
            # Retain the original candidate's mapping when rechecking its receipt.
            candidate_git_tree = previous_context.get('candidate_git_tree')
        context = {'round':record.index, 'tree':record.tree, 'task':task, 'final':final,
                **({'candidate_git_tree': candidate_git_tree} if candidate_git_tree else {}),
                **({'publication_tree': publication_tree} if publication_tree else {}),
                'requirement_cycle':len(self.requirement_cycles)+1,
                'business_update_count':self._business_update_count,
                **({'deployment_evidence': deployment.fingerprint(self.config.cwd, self.run_dir, self.config.requirement)}
                   if self.config.task_type == 'deployment' else {}),
                'module_ids':sorted(ids),
                'commands':list(dict.fromkeys(commands)),
                'configured_checks':list(self.config.checks),
                **({'check_source_aliases': self.config.check_source_aliases} if self.config.check_source_aliases else {}),
                **({'external_deliveries': {
                    item['task']['id']: item['external_delivery'] for item in self.function_tasks.accepted
                    if 'external_delivery' in item}}
                   if any('external_delivery' in item for item in self.function_tasks.accepted) else {}),
                'check_timeout_s':self.config.check_timeout_s,
                'provider_config':self._provider_config(), 'reviewer_model':self._reviewer_model(),
                'worker_model':self.config.model, 'requirement':self.config.requirement,
                'acceptance':self.config.acceptance, 'quality_policy':self.config.quality_policy,
                'direction_ids':[message['id'] for message in self.directions.messages()]}
        publication_ids = list((task or {}).get('publication_check_ids', []))
        if task and publication.get('round') == record.index and publication.get('assignment_rebased'):
            catalog = self._function_check_catalog(task)
            extra = [key for key, command in catalog.items() if key.startswith('auto:') and command in commands]
            if digest := publication.get('resolution_digest'):
                context['resolution_digest'] = digest
                for key in task['check_ids']:
                    command = catalog[key]
                    args = check_git_tree.registered_runner(self.config.cwd, command)
                    if command == 'git diff --check' or args and not args.git_tree:
                        extra.append(key)
            publication_ids = list(dict.fromkeys([*publication_ids, *extra]))
            context['rebased_publication_check_ids'] = publication_ids
        if publication_ids:
            last_publication = getattr(self.git_history, 'last_business_commit', {})
            published_round = (last_publication.get('round') == record.index
                               and publication.get('commit') == last_publication.get('candidate_tree')
                               and last_publication.get('commit') == self.git_history.business_head['commit'])
            try:
                if task.get('publication_source_task'):
                    source = self._historical_publication(task, self.function_tasks)
                    context['publication_tree'] = source['tree']
                    context['publication_source'] = source
                bound = self._publication_check_plan(task, context.get('publication_tree'),
                    base=last_publication['parent'] if published_round else None, ids=publication_ids)
            except (OSError, ValueError, GitHistoryError, subprocess.SubprocessError) as exc:
                context['publication_check_error'] = '无法在实际发布树执行派单检查。' + str(exc)
            else:
                context['publication_checks'] = bound
                replacements = candidate_checks.publication_commands(context)
                context['commands'] = list(dict.fromkeys(replacements.get(command, command) for command in commands))
        if self._verification_only() and 'publication_check_error' not in context:
            from auto_monitor.automatic_checks import publication_checks

            try:
                approved = publication_checks(self.config.cwd, self.run_dir, task['module_id'],
                                              context.get('publication_tree'), record.index)
            except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
                context['publication_check_error'] = '无法执行已授权的本地补验。' + str(exc)
            else:
                if approved:
                    context['automatic_checks'] = approved
                    context['commands'] = list(dict.fromkeys([*context['commands'],
                                                              *(item['command'] for item in approved)]))
        if not fixed_only:
            supplemental = record.watcher_result.get('supplemental_checks', [])
            if supplemental:
                binding = candidate_checks.digest(context)
                applicable = [item for item in supplemental
                              if 'git_tree' not in item or item.get('binding') == binding]
                if applicable:
                    context['supplemental_checks'] = applicable
                    context['commands'] = list(dict.fromkeys([*context['commands'], *(item['command'] for item in applicable)]))
        if not fixed_only and not final and task and self.config.task_type == 'code':
            if reusable := self._bound_reuse_keys(context):
                context['bound_reuse_keys'] = reusable
        return context

    def _historical_publication(self, task, ledger):
        """Resolve an accepted prerequisite through its saved business publication."""
        history = self.git_history
        source_id = task['publication_source_task']
        source = next((row for row in ledger.accepted if row['task']['id'] == source_id), None)
        if not isinstance(history, ApprovedHistory) or not history.business_commits or not source:
            raise ValueError(f'前置派单 {source_id} 缺少已验收的本地发布记录。')
        index = source['round']
        path = (history.directory / f'{index:03d}-reviewer.json').relative_to(history.root).as_posix()
        try:
            data = json.loads(history.git('--no-replace-objects', 'show', f'{history.head}:{path}'))
        except GitHistoryError as exc:
            raise ValueError(f'前置派单 {source_id} 缺少第 {index} 轮的 Git 审核记录。') from exc
        review = data.get('result', {})
        business = review.get('business_commit', {})
        commit = business.get('commit', '')
        if (data.get('project') != str(history.cwd) or data.get('round') != index or data.get('role') != 'reviewer'
                or review.get('task_id') != source_id or review.get('task_status') != 'accepted'
                or review.get('tree') != source['tree'] or business.get('round') != index
                or business.get('ref') != history.business_head['ref']
                or not re.fullmatch(r'[0-9a-f]{40}|[0-9a-f]{64}', commit)
                or history.git('--no-replace-objects', 'merge-base', commit, history.business_head['commit'],
                               check=False).decode().strip() != commit):
            raise ValueError(f'前置派单 {source_id} 的审核、工作区或业务提交无法相互核对。')
        tree = history.git('--no-replace-objects', 'rev-parse', commit + '^{tree}').decode().strip()
        catalog = self._function_check_catalog(task)
        for check_id in task['publication_check_ids']:
            args = check_git_tree.registered_runner(self.config.cwd, catalog[check_id])
            if (not args or args.path not in source['task']['test_files']
                    or args.setup_revision or args.observations or (args.git_tree and args.git_tree != [tree])):
                raise ValueError(f'检查 {check_id} 须使用前置派单 {source_id} 已验收的原测试。')
        return {'task_id': source_id, 'round': index, 'commit': commit, 'tree': tree}

    def _publication_check_plan(self, task, tree, *, base=None, ids=None):
        if not tree or not isinstance(self.git_history, ApprovedHistory):
            raise ValueError('缺少 Watcher 登记的发布树。')
        catalog = self._function_check_catalog(task)
        if base is None:
            base = self.git_history.business_head['commit']
        ids = task['publication_check_ids'] if ids is None else ids
        if any(catalog[key] in getattr(self, '_check_aliases', {}) for key in ids):
            raise ValueError('发布树检查须使用 Git 隔离根，当前检查已配置其他源码入口。')
        return [{'check_id': key, 'git_tree': tree, 'original': catalog[key],
                 'command': check_git_tree.bind_publication_check(self.config.cwd, catalog[key], tree, base)}
                for key in ids]

    def _approved_supplemental_test(self, path, name, module_id):
        from auto_monitor.workspace import _file_token
        protected = self.quality.protected(self.config.cwd)
        if str(path) in protected and _file_token(path) == protected[str(path)]:
            return True
        for record in reversed(self._records):
            receipt = record.watcher_result.get('candidate_checks') or {}
            context = receipt.get('context') or {}
            task = context.get('task') or {}
            authored = task.get('review_test') or {}
            if (record.role == 'worker' and task.get('module_id') == module_id
                    and authored.get('path') == name
                    and path.stat().st_size <= 128 * 1024
                    and path.read_bytes() == authored['source'].encode('utf-8')
                    and candidate_checks.valid(receipt, self.run_dir, context)):
                return True
        return False

    def _check_manifest(self, task, commands, supplemental=()):
        catalog = (self._function_check_catalog(task) if self._function_gate and task
                   else {f'check:{index}': command for index, command in enumerate(self.config.checks, 1)})
        requested = {item['command']: item for item in supplemental}
        manifest = {}
        for index, command in enumerate(commands, 1):
            request = requested.get(command, {})
            ids = [key for key, value in catalog.items() if value == request.get('original', command)]
            if request.get('check_id') and request['check_id'] not in ids:
                ids.append(request['check_id'])
            manifest[command] = {'position': index, 'check_ids': ids,
                                 **check_git_tree.describe_check(self.config.cwd, command)}
            if approval := request.get('setup_approval'):
                manifest[command]['setup_approval'] = approval
        return manifest

    def _candidate_receipt_summary(self, receipt):
        context = receipt['context']
        additions = [*context.get('supplemental_checks', []), *context.get('publication_checks', []),
                     *context.get('automatic_checks', [])]
        manifest = self._check_manifest(context.get('task'), context['commands'], additions)
        summary = candidate_checks.review_summary(receipt, manifest)
        summary['workspace_fingerprint'] = context['tree']
        if context.get('candidate_git_tree'):
            summary['candidate_git_tree'] = context['candidate_git_tree']
        return summary

    def _bound_reuse_keys(self, context):
        from auto_monitor.local_tests import bound_reuse_key

        approved = set(self.quality.config.get('reusable_check_ids', []))
        if not approved:
            return {}
        additions = [*context.get('publication_checks', []), *context.get('supplemental_checks', []),
                     *context.get('automatic_checks', [])]
        checks = self._check_manifest(context['task'], context['commands'], additions)
        declared = self.quality.config.get('check_inputs', {})
        reusable = {}
        for command, row in checks.items():
            if (row.get('setup_approval') or not row.get('git_trees') or not (approved & set(row['check_ids']))
                    or command in getattr(self, '_check_aliases', {})):
                continue
            inputs = sorted({path for key in row['check_ids'] for path in declared.get(key, [])})
            if key := bound_reuse_key(self.config.cwd, command, inputs):
                reusable[command] = {'key': key, 'inputs': inputs}
        return reusable

    def _reusable_bound_checks(self, record, context):
        keys = context.get('bound_reuse_keys', {})
        if not keys or self._pending_directions():
            return {}
        available = {}
        for prior in reversed(self._records):
            if prior.role != 'worker' or prior.index >= record.index:
                continue
            receipt = prior.watcher_result.get('candidate_checks', {})
            previous = receipt.get('context', {})
            matching = {command: spec for command, spec in previous.get('bound_reuse_keys', {}).items()
                        if keys.get(command) == spec and command not in available}
            comparable = ('tree', 'publication_tree', 'business_update_count', 'requirement_cycle',
                          'direction_ids', 'check_timeout_s', 'check_source_aliases', 'configured_checks', 'quality_policy')
            if (not matching or any(context.get(key) != previous.get(key) for key in comparable)
                    or not receipt.get('passed') or not candidate_checks.valid(receipt, self.run_dir, previous)):
                continue
            for command, result in zip(previous['commands'], receipt['checks']):
                if command in matching and result['command'] == redact(command) and result['status'] == 'passed':
                    available[command] = result, receipt['logs'][result['log']], matching[command]
            if available.keys() == keys.keys():
                break
        return available

    def _supplemental_check_context(self, record):
        task = self.function_tasks.current
        context = self._candidate_check_context(record)
        receipt = record.watcher_result.get('candidate_checks')
        if (not self._verification_only() or record.verdict.task_id != task['id']
                or self._unplanned_directions() or self._pending_directions() or self._business_head_changed()
                or workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != record.tree
                or not candidate_checks.valid(receipt, self.run_dir, context)
                or not receipt['passed']):
            raise ValueError('补跑前需要与当前候选一致的有效检查记录，且现有检查须先通过。')
        return context

    def _observation_check_options(self, receipt):
        """Offer only passed, unmodified tests with an approved Git binding."""
        context = receipt['context']
        options = []
        for command in context['commands']:
            log = receipt['passed_commands'].get(command)
            args = check_git_tree.registered_runner(self.config.cwd, command)
            if (not log or not args or not args.git_tree or not args.test_blob
                    or args.setup_revision is not None or args.observations
                    or not (args.runner == 'cargo' or args.runner == 'unittest' and args.expect_rust_test)):
                continue
            options.append({'path': args.path, 'git_trees': args.git_tree,
                            'test_blob': args.test_blob, 'log': log})
        return options

    def _git_tree_check_options(self, record):
        task = self.function_tasks.current
        receipt = record.watcher_result.get('candidate_checks', {}) if record else {}
        if (not self._verification_only() or not receipt.get('passed')
                or record.verdict.task_id != task['id'] or receipt['context'].get('task') != task):
            return {}
        context = receipt['context']
        commands = self._assignment_check_commands(task)
        trees = {context['publication_tree']} if context.get('publication_tree') else set()
        checks = {}
        for key, command in self._function_check_catalog(task).items():
            if command not in commands:
                continue
            args = check_git_tree.registered_runner(self.config.cwd, command)
            if args is not None:
                trees.update(args.git_tree)
                checks[key] = {'test': args.path, 'already_bound': args.git_tree}
            elif command == 'git diff --check':
                checks[key] = {'requires_base': True}
        bases = sorted({value['commit'] for value in (
            getattr(self.git_history, 'business_head', {}),
            getattr(self.git_history, 'last_business_commit', {}),
        ) if value.get('commit')})
        if not bases:
            checks = {key: item for key, item in checks.items() if not item.get('requires_base')}
        return {'git_trees': sorted(trees), 'bases': bases, 'checks': checks} if trees and checks else {}

    def _git_tree_supplements(self, record, requests):
        if any(item.get('git_tree') == record.tree for item in requests if isinstance(item, dict)):
            context = record.watcher_result.get('candidate_checks', {}).get('context', {})
            raise ValueError('git_tree 误填了工作区指纹 ' + record.tree + '。请使用已登记的实际 Git 树：'
                             + str(context.get('candidate_git_tree') or context.get('publication_tree') or '见正式回执') + '。')
        context = self._supplemental_check_context(record)
        options = self._git_tree_check_options(record)
        if not options or not requests or not check_git_tree.requests_valid(requests):
            raise ValueError('补验须引用当前派单已批准的检查和完整 Git 树标识。')
        catalog = self._function_check_catalog(self.function_tasks.current)
        binding = candidate_checks.digest(self._candidate_check_context(record, fixed_only=True))
        commands = set(context['commands'])
        additions = []
        for item in requests:
            key, tree, base = item['check_id'], item['git_tree'], item['base']
            if (key not in options['checks'] or tree not in options['git_trees']
                    or base and base not in options['bases']):
                raise ValueError('补验引用了当前派单未批准的检查、候选树或业务基线。')
            try:
                executable = check_git_tree.supplemental_command(self.config.cwd, catalog[key], item, commands)
            except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
                raise ValueError(f'无法核对检查 {key} 在候选树 {tree} 上的测试输入。') from exc
            if executable is None:
                raise ValueError(f'检查 {key} 已在候选树 {tree} 上登记，请复核对应回执。')
            additions.append({**item, 'command': executable, 'binding': binding})
            commands.add(executable)
        self._validate_supplemental_limit(record, additions)
        return additions

    @staticmethod
    def _validate_supplemental_limit(record, additions):
        saved = record.watcher_result.get('supplemental_checks', [])
        if not additions or len(saved) + len(additions) > 3:
            raise ValueError('补跑没有新增检查，或已达到本轮的补跑上限。请核对现有结果。')

    def _save_supplemental_checks(self, record, additions):
        self._validate_supplemental_limit(record, additions)
        saved = record.watcher_result.get('supplemental_checks', [])
        record.watcher_result['supplemental_checks'] = [*saved, *additions]
        self._event('supplemental_checks_queued', round=record.index, task_id=record.verdict.task_id,
                    paths=[item['path'] for item in additions if 'path' in item],
                    check_ids='、'.join(item['check_id'] for item in additions if 'git_tree' in item))

    def _queue_supplemental_checks(self, record, review):
        if review.git_tree_checks:
            self._save_supplemental_checks(record, self._git_tree_supplements(record, review.git_tree_checks))
            return
        self._save_supplemental_checks(record, self._supplemental_check_additions(record, review.supplemental_checks))

    def _supplemental_check_additions(self, record, requests):
        from auto_monitor.local_tests import command

        context = self._supplemental_check_context(record)
        task = self.function_tasks.current
        related = {item['id'] for item in self.audit.items if task['module_id'] in item['module_ids']}
        related.update(item['id'] for item in self.audit.pending({task['module_id']}))
        additions = []
        commands = set(context['commands'])
        for item in requests:
            name = item['path']
            if item['criterion_id'] not in task['criterion_ids'] or item['audit_id'] not in related:
                raise ValueError('补跑请求必须关联当前派单的验收条目和本模块的审核记录。')
            observations = item.get('observations') or None
            tree = item.get('git_tree')
            path = self.config.cwd / name
            relative = Path(name)
            if relative.is_absolute() or '..' in relative.parts or str(relative) != name:
                raise ValueError('补验测试须使用当前仓库内的原始相对路径。')
            approved = None
            if observations:
                for existing in context['commands']:
                    args = check_git_tree.registered_runner(self.config.cwd, existing)
                    if (args and args.path == name and tree in args.git_tree
                            and args.test_blob == item['test_blob'] and not args.observations
                            and args.setup_revision is None):
                        approved = existing
                        break
            try:
                executable = approved or command(self.config.cwd, name)
                if path.resolve() != path or not executable or not approved and (
                        not path.is_file() or not self._approved_supplemental_test(path, name, task['module_id'])):
                    raise ValueError('Test lacks approval')
            except (OSError, ValueError, RuntimeError) as exc:
                raise ValueError('这个测试尚未获准由 Watcher 补跑：' + name) from exc
            request = {key: value for key, value in item.items() if key not in {'git_tree', 'setup_revision', 'observations'}}
            if observations:
                request['observations'] = observations
            revision = item.get('setup_revision')
            if tree:
                try:
                    if tree != context.get('publication_tree') and not approved:
                        history = self.git_history
                        if (not item.get('test_blob') or revision is not None
                                or not isinstance(history, ApprovedHistory) or not history.work_head
                                or tree not in history.git('--no-replace-objects', 'log', '--format=%T', history.work_head,
                                                           history.business_head['commit'] or history.work_head).decode().splitlines()):
                            raise ValueError('历史树补验须引用本任务已保存的 Git 树和原测试对象。')
                    if item.get('test_blob') and check_git_tree.tree_entries(
                            self.config.cwd, tree, name)[name][1] != item['test_blob']:
                        raise ValueError('补验请求的 Git 测试对象与指定树不一致。')
                    if observations:
                        original = subprocess.check_output(
                            ['git', '--no-replace-objects', '-C', str(self.config.cwd),
                             'cat-file', 'blob', item['test_blob']], timeout=15)
                        test_observation.instrument(original, observations)
                    executable = check_git_tree.supplemental_command(
                        self.config.cwd, executable, {'git_tree': tree, 'base': ''}, commands,
                        setup_revision=revision, observations=observations)
                except (OSError, GitHistoryError, subprocess.SubprocessError) as exc:
                    raise ValueError('无法核对发布树中的原测试对象：' + name) from exc
                request.update(git_tree=tree, base='', check_id='test:' + name,
                               binding=candidate_checks.digest(self._candidate_check_context(record, fixed_only=True)))
            if executable is not None and executable not in commands:
                if revision is not None:
                    if not tree or not test_asset(name) or str(path) not in self.quality.protected(self.config.cwd):
                        raise ValueError('测试准备修订仅适用于已锁定的正式测试文件和发布树。')
                    blob = check_git_tree.registered_runner(self.config.cwd, executable).test_blob
                    try:
                        with path.open('rb') as source:
                            revised = test_setup_revision.revised_source(source.read(128 * 1024 + 1), revision, blob)
                    except OSError as exc:
                        raise ValueError('无法读取受保护的测试准备代码。' + name) from exc
                    request['setup_approval'] = self._approve_test_setup(
                        record, request, revision, test_setup_revision.object_id(revised, blob))
                additions.append({**request, 'command': executable})
                commands.add(executable)
        self._validate_supplemental_limit(record, additions)
        return additions

    def _approve_test_setup(self, record, request, revision, revised_blob):
        from auto_monitor.directions import Directions

        directions = self.directions.messages()
        binding = {'task': self.function_tasks.current, 'tree': request['git_tree'],
                   'receipt': record.watcher_result['candidate_checks']['digest'],
                   'request': request, 'revision': revision, 'revised_blob': revised_blob,
                   'reviewer': self._provider_config(), 'model': self._reviewer_model()}
        name = f'test-setup-review-{candidate_checks.digest(binding)}.json'
        saved = Directions(self.run_dir).read(name)
        if not saved:
            schema = self.schema_path
            self.schema_path = self.run_dir / 'test-setup-review.schema.json'
            try:
                write_json(self.schema_path, {
                    'type': 'object', 'additionalProperties': False,
                    'properties': {'approved': {'type': 'boolean'}, 'summary': {'type': 'string'}},
                    'required': ['approved', 'summary'],
                })
                index = 2300000 + self._agent_calls
                prompt = ('独立复核这项只读补验的测试准备修订。读取原 Git 树上的测试文件和相关日志，'
                          '逐一核对原测试入口、操作、断言与预期。仅当替换完整保留原有断言和验证行为、'
                          '只修正失效的测试准备，且能在该候选上合法运行时填写 approved=true。'
                          '若测试准备本身是本派单要验证的功能，或改动会跳过测试、屏蔽错误或改变预期，须退回。'
                          '只返回判断和依据，不编辑文件，不验收业务候选。\n'
                          + json.dumps(binding, ensure_ascii=False))
                turn = self._invoke(self.config.reviewer, prompt, '', role='reviewer', index=index,
                    model=self._reviewer_model(), extra_args=self.config.reviewer_extra_args,
                    read_only=True, direction_snapshot=directions)
                self._active_reviewer_id = turn.session_id
            finally:
                self.schema_path = schema
                self._close_requirement_reviewer()
            if turn.exit_code or turn.interruption or turn.timed_out:
                raise ValueError(f'测试准备独立复核未完成。请查看 {turn.output_path.name}。')
            try:
                outcome = json.loads(turn.text)
            except ValueError:
                outcome = None
            if (not isinstance(outcome, dict) or set(outcome) != {'approved', 'summary'}
                    or type(outcome['approved']) is not bool or not isinstance(outcome['summary'], str)
                    or not outcome['summary'].strip() or len(outcome['summary']) > 2000):
                raise ValueError(f'测试准备独立复核未返回有效结论。请查看 {turn.output_path.name}。')
            self._process_control()
            if self._stop or self.directions.messages() != directions:
                raise ValueError('测试准备复核期间收到新的控制指令或用户要求。')
            self._supplemental_check_context(record)
            saved = {**outcome, 'log': turn.output_path.name}
            write_json(self.run_dir / name, saved, durable=True)
        if saved.get('approved') is not True:
            raise ValueError('测试准备修订未通过独立复核。请查看 ' + name + '。')
        self._event('test_setup_revision_approved', round=record.index, path=request['path'], review=name)
        return {'review': name, 'original_blob': revision['test_blob'], 'revised_blob': revised_blob}

    def _repair_preflight(self, record, reviewer, last_review):
        """Reject an incomplete repair before repeating costly delivery checks.

        Readiness is never approval: it still requires checks and a fresh review.
        Keep function dispatch on its existing check/review contract.
        """
        if (not self._uses_candidate_checks(record) or self.config.function_dispatch or reviewer.name == 'paseo'
                or self.config.task_type != 'code' or not self.audit.pending(set(record.verdict.module_ids))
                or record.watcher_result.get('candidate_checks')):
            return None
        submitted = {item.index:item for item in self._records if item.role == 'worker'}
        rejected = set()
        for previous in reversed(self._records):
            if previous.role != 'reviewer':
                continue
            if previous.delivery.get('status') == 'accepted':
                break
            # Rejected reviews may intentionally accept no module_ids. Scope
            # those findings to their actual worker handoff, never all modules.
            prior_worker = submitted.get(previous.index)
            ids = previous.verdict.module_ids or (prior_worker.verdict.module_ids if prior_worker else [])
            if (not previous.failure and not previous.interruption and not previous.verdict.parse_error
                    and previous.verdict.status == 'continue' and previous.verdict.gaps
                    and set(ids) & set(record.verdict.module_ids)):
                rejected.add(previous.index)  # Report retries are one candidate.
        if len(rejected) < 2:
            return None
        context_digest = candidate_checks.digest(self._candidate_check_context(record))
        saved = record.watcher_result.get('repair_preflight', {})
        if saved.get('status') == 'ready' and saved.get('context_digest') == context_digest:
            return None  # Only skip another preliminary screen, never the final gate.
        self._process_control()
        if self._stop:
            return None  # The normal check boundary handles the saved stop.
        prompt = self._review_prompt(record.index, record.verdict, Path(record.output_path), record.tree, last_review)
        prompt += (
            '\n\nREPAIR PREFLIGHT ONLY: previous candidates repeatedly failed code review. '
            'Check all named repairs, entry points, callers and failure paths together BEFORE expensive checks. '
            'List every currently known concrete blocker for the submitted modules in one response; '
            'do not expand the original requirements or block these modules on unrelated future work. '
            'Use status=continue with gaps for incomplete code, and preserve existing AUD IDs. '
            'Use status=done only to indicate code is ready for watcher checks, never delivery approval. '
            'No fixed checks have run for this candidate yet: their absence is not a preflight gap. '
            'Return issue_resolutions=[]; audit closures require the subsequent check-backed review. '
            'Do not run tests, edit files, publish, or request identical worker resubmission if ready. '
            'Watcher must run the mandatory checks and obtain a fresh independent review before acceptance.')
        self._event('repair_preflight_started', round=record.index, role='reviewer')
        turn = self._invoke(reviewer, prompt, '', role='reviewer', index=record.index,
            model=self._reviewer_model(), extra_args=self.config.reviewer_extra_args, read_only=True)
        # Preserve the preliminary transcript when the formal review uses the
        # normal reviewer filenames later in this same round.
        for suffix in ('.log', '-text.md', '-prompt.md'):
            source = self.run_dir/f'{record.index:03d}-reviewer{suffix}'
            if source.is_file() and not source.is_symlink():
                source.replace(self.run_dir/f'{record.index:03d}-reviewer-preflight{suffix}')
        turn.output_path = self.run_dir/f'{record.index:03d}-reviewer-preflight.log'
        if workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != record.tree:
            if self._business_head_changed():
                raise BusinessHeadChanged('Business HEAD changed during repair preflight')
            raise RecoveryError('Workspace changed during read-only repair preflight; no approval applied')
        value = self._verdict_from_turn(turn, role='reviewer')
        failure = _failure_reason(turn, value) or turn.interruption
        actionable = (not failure and not value.parse_error and value.status in {'continue','blocked'}
                      and bool(value.gaps or value.blockers) and not value.issue_resolutions)
        record.watcher_result['repair_preflight'] = {
            'status':'changes_required' if actionable else 'ready' if _accepted(value) and not failure else 'invalid',
            'tree':record.tree, 'context_digest':context_digest, 'output_file':turn.output_path.name,
            'summary':value.summary, 'rejected_candidates':len(rejected)}
        self._event('repair_preflight', round=record.index, **record.watcher_result['repair_preflight'])
        self._write_state(self._records, 'running', 0, '', record.tree)
        if actionable:
            # Existing review processing records these findings without granting
            # delivery. The next worker sees one complete repair handoff.
            return turn
        if failure:
            return turn  # Authentication, stop and transport retain normal handling.
        return None

    def _reuse_module_checks(self, record, context):
        """Carry an accepted module's exact checks into an unchanged handoff."""
        if (self.config.task_type != 'code' or self.config.function_dispatch
                or self._pending_directions()
                or workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != record.tree):
            return False
        # A final report may cover previously accepted modules awaiting
        # revalidation. Joint coverage is still checked after independent review.
        if context['final'] and (self.modules.coverage(record.verdict)
                or any(item['status'] != 'accepted' and not item['round']
                       for item in self.modules.items.values())):
            return False
        previous = next((item for item in reversed(self._records) if item.role == 'worker'
                         and item.index < record.index and item.watcher_result.get('candidate_checks')), None)
        if previous is None:
            return False
        receipt = previous.watcher_result['candidate_checks']
        old = receipt.get('context')
        # Reporting scope changes; all execution inputs, commands and source
        # must match. Never reuse an approval, partial result or old failed log.
        if (not candidate_checks.valid(receipt, self.run_dir, old) or not receipt['passed']
                or not receipt['complete'] or receipt['source_changed'] or old.get('task') is not None
                or old.get('final') is not False):
            return False
        execution = lambda value: {k:v for k,v in value.items() if k not in {'round','final','module_ids'}}
        if execution(old) != execution(context):
            return False
        approved = next((item for item in reversed(self._records)
                         if item.role == 'reviewer' and item.index == previous.index
                         and item.delivery.get('status') == 'accepted'), None)
        if (approved is None or approved.failure or approved.interruption
                or approved.delivery.get('status') != 'accepted'
                or not self._candidate_approval(approved, previous)):
            return False
        # Keep a current-round copy so retention of older rounds cannot remove
        # the final review's evidence. These are historical executions, not reruns.
        import copy
        results = copy.deepcopy(receipt['checks'])
        copies = []
        for index, result in enumerate(results, 1):
            source = self.run_dir/result['log']
            try:
                content = candidate_checks.verified_log(source, receipt['logs'].get(result['log']))
            except (OSError, EOFError, ValueError):
                # Historical evidence can become unavailable after validation.
                # No current-round logs have been written yet, so checks can rerun.
                return False
            target = self.run_dir/f'{record.index:03d}-check-{index:02d}.log'
            if target.exists() or target.is_symlink():
                return False
            result['log'] = target.name
            copies.append((target, content))
        for target, content in copies:
            with target.open('xb') as stream:
                stream.write(content)
        self._write_acceptance_snapshot(record.index, record.tree, context['final'], results, [], False, False)
        reused = candidate_checks.create(self.run_dir, context, {'checks':results}, True)
        reused.update(scope_gaps=[], target_hashes={}, failures=[],
                      reused_from={'round':previous.index,'checks_digest':receipt['digest']})
        reused['digest'] = candidate_checks.digest({k:v for k,v in reused.items() if k != 'digest'})
        record.watcher_result['candidate_checks'] = reused
        self._delivery_tree = record.tree
        self._event('module_checks_reused_for_final' if context['final'] else 'module_checks_reused',
                    round=record.index, from_round=previous.index, tree=record.tree)
        return True

    def _prepare_candidate_checks(self, record):
        """Execute checks before review; a successful receipt survives a restart."""
        import copy
        context = copy.deepcopy(self._candidate_check_context(record))
        if record.watcher_result.get('supplemental_checks'):
            record.watcher_result['supplemental_checks'] = context.get('supplemental_checks', [])
        previous = record.watcher_result.get('candidate_checks')
        if candidate_checks.valid(previous, self.run_dir, context) and previous['passed'] and previous['complete']:
            self._delivery_tree = record.tree
            self._event('candidate_checks_reused', round=record.index, tree=record.tree)
            return
        if not previous and self._reuse_module_checks(record, context):
            return
        prior_results = []
        same_checked_candidate = None
        if previous:
            old = previous.get('context', {})
            if (old == context and not previous.get('source_changed')
                    and candidate_checks.valid(previous, self.run_dir, context)):
                same_checked_candidate = previous
                for command, result in zip(context['commands'], previous['checks']):
                    if result.get('status') != 'passed' or result.get('command') != command:
                        break
                    prior_results.append(result)
            compare = lambda value: {key: item for key, item in value.items()
                                     if key not in {'commands', 'supplemental_checks', 'bound_reuse_keys'}}
            if (context.get('supplemental_checks') and previous.get('passed')
                    and candidate_checks.valid(previous, self.run_dir, old)
                    and compare(old) == compare(context)
                    and old.get('bound_reuse_keys', {}) == {
                        command: key for command, key in context.get('bound_reuse_keys', {}).items() if command in old['commands']}
                    and len(old['commands']) < len(context['commands'])
                    and old['commands'] == context['commands'][:len(old['commands'])]):
                prior_results = previous['checks']
            archived = candidate_checks.archive(self.run_dir,previous)
            if archived:
                record.watcher_result['candidate_checks_history'] = [
                    *record.watcher_result.get('candidate_checks_history',[])[-19:], archived]
        verdict = copy.deepcopy(record.verdict)
        snapshot = {'checks':[]}
        passed = False
        scope_gaps = []
        local_keys = self._local_check_keys(context)
        reusable = self._reusable_local_checks(context, local_keys)
        reusable.update(self._reusable_bound_checks(record, context))
        from auto_monitor.saved_tree_recovery import retained_checks

        retained = retained_checks(self, context)
        # Early precondition failures may return without executing a command.
        # Never attach the preceding attempt's snapshot to this new receipt.
        self._write_acceptance_snapshot(record.index, record.tree, context['final'], [], [], True, False)
        try:
            # A structural scope defect belongs to the reviewer/worker repair
            # path. Do not run an assignment's tests on an unauthorized edit.
            scope_gaps = self._function_scope_problems() if self._function_gate else []
            if context.get('publication_check_error'):
                scope_gaps.append(context['publication_check_error'])
            if scope_gaps:
                verdict.gaps.extend(scope_gaps)
            else:
                passed = self._delivery_checks(record.index, verdict, final=context['final'],
                    expected_tree=record.tree, module_ids=set(context['module_ids']),
                    function_commands=context['commands'], pre_review=True, reusable=reusable,
                    prior_results=prior_results, receipt_context=context, saved_tree_results=retained)
        finally:
            # Budget and stop exceptions still keep the checks captured so far.
            path = self.run_dir/'acceptance-results.json'
            if path.is_file() and not path.is_symlink():
                saved = json.loads(path.read_text(encoding='utf-8'))
                if saved.get('round') == record.index and saved.get('tree') == record.tree:
                    snapshot = saved
            receipt = candidate_checks.create(self.run_dir, context, snapshot, passed)
            receipt['scope_gaps'] = list(scope_gaps)
            receipt['target_hashes'] = dict(getattr(self,'_function_target_hashes',None) or {})
            receipt['failures'] = list(verdict.gaps[len(record.verdict.gaps):])
            receipt['digest'] = candidate_checks.digest({key:value for key,value in receipt.items() if key!='digest'})
            record.watcher_result['candidate_checks'] = receipt
            if same_checked_candidate and self._verification_only():
                from auto_monitor.field_handoff import rebind_after_check_retry
                rebind_after_check_retry(self.run_dir, same_checked_candidate, receipt, context)
            if (local_keys and passed and candidate_checks.valid(receipt, self.run_dir, context)
                    and local_keys == self._local_check_keys(context)):
                self._local_check_receipt = (receipt, local_keys)
            if self.config.function_dispatch and self.function_tasks.current:
                from auto_monitor.experience import Experience
                try:
                    if (candidate_checks.valid(receipt,self.run_dir,context)
                            and (receipt['passed'] or candidate_checks.observed_assertion_failure(receipt,self.run_dir))):
                        Experience(self.config.cwd,self.run_dir).observe(self.function_tasks.current,receipt)
                except (OSError, ValueError, LockError) as exc:
                    self.log('Project experience update deferred: ' + redact(str(exc)))
            self._write_state(self._records, 'running', 0, '', record.tree)
        self._event('candidate_checks_completed', round=record.index, tree=record.tree, passed=passed)

    def _local_check_keys(self, context):
        task = context['task']
        if (not self._function_gate or self.config.task_type != 'code' or context['final']
                or not task or task.get('kind') not in (None, 'verification')):
            return {}
        from auto_monitor.local_tests import reuse_key
        return {command: key for command in context['commands']
                if command not in self.config.checks and (key := reuse_key(self.config.cwd, command)) is not None}

    def _reusable_local_checks(self, context, keys):
        if not keys or self._local_check_receipt is None:
            return {}
        receipt, previous_keys = self._local_check_receipt
        previous = receipt['context']
        scope_fields = {'round', 'task', 'commands', 'module_ids'}
        execution = {key: value for key, value in previous.items() if key not in scope_fields}
        if (execution != {key: value for key, value in context.items() if key not in scope_fields}
                or not candidate_checks.valid(receipt, self.run_dir, previous)):
            return {}
        return {command: (result, receipt['logs'][result['log']], keys[command])
                for command, result in zip(previous['commands'], receipt['checks'])
                if command in keys and keys[command] == previous_keys.get(command)}

    def _reuse_local_check(self, index, number, command, saved, tree, results):
        if saved is None:
            return False
        from auto_monitor.local_tests import bound_reuse_key, reuse_key

        result, digest, key = saved
        if isinstance(key, dict):
            valid = bound_reuse_key(self.config.cwd, command, key['inputs']) == key['key']
        else:
            valid = reuse_key(self.config.cwd, command) == key
        if not valid:
            return False
        original = self.run_dir / result['log']
        try:
            content = candidate_checks.verified_log(original, digest)
        except (OSError, EOFError, ValueError):
            return False
        target = self.run_dir / f"{index:03d}-check-{number:02d}.log"
        if target.is_symlink():
            return False
        target.write_bytes(content)
        results.append({**result, 'log': target.name, 'reused_from': result.get('reused_from', original.name)})
        self._event('local_check_reused', round=index, tree=tree, log=target.name, source=original.name)
        return True

    def _repeated_reviewer_test_failure(self, record):
        task = self.function_tasks.current
        if not task or not task.get('review_test') or self._pending_directions():
            return None
        from auto_monitor.local_tests import command

        receipt = record.watcher_result['candidate_checks']
        context = self._candidate_check_context(record)
        check_command = command(self.config.cwd, task['review_test']['path'])
        if (not check_command or not candidate_checks.valid(receipt, self.run_dir, context)
                or not receipt['complete'] or receipt['source_changed']):
            return None
        logged_command = redact(check_command)
        signature = candidate_checks.assertion_signature(receipt, self.run_dir, logged_command)
        if signature is None:
            return None
        previous = next((item for item in reversed(self._records)
                         if item.role == 'worker' and item.index < record.index), None)
        if not previous or previous.verdict.task_id != task['id'] or previous.tree != record.tree:
            return None
        review = next((item for item in reversed(self._records)
                       if item.role == 'reviewer' and item.index == previous.index), None)
        if (not review or review.failure or review.interruption or review.verdict.parse_error
                or review.verdict.task_status != 'changes_required'):
            return None
        old = previous.watcher_result.get('candidate_checks')
        if not candidate_checks.valid(old, self.run_dir, {**context, 'round': previous.index}):
            return None
        if (not old['complete'] or old['source_changed']
                or candidate_checks.assertion_signature(old, self.run_dir, logged_command) != signature
                or [item['status'] for item in old['checks']] != [item['status'] for item in receipt['checks']]):
            return None
        failure = next(item for item in receipt['checks'] if item['command'] == logged_command)
        return {'task_id': task['id'], 'test': task['review_test']['path'], 'previous_round': previous.index,
                'log': failure['log'], 'tree': record.tree}

    def _review_check_results(self, record):
        """Load the check stage's result once, before handing the candidate to the reviewer."""
        receipt = record.watcher_result.get('candidate_checks')
        context = self._candidate_check_context(record)
        if not candidate_checks.valid(receipt, self.run_dir, context):
            return ['Pre-review check receipt does not match the submitted candidate'], []
        if not receipt['passed'] or not receipt['complete'] or receipt['source_changed']:
            return receipt.get('failures') or ['Pre-review checks did not pass'], receipt.get('scope_gaps', [])
        self._function_target_hashes = dict(receipt.get('target_hashes', {}))
        return [], []

    @staticmethod
    def _git_tree_checks_failed(record):
        receipt = record.watcher_result.get('candidate_checks', {})
        commands = {redact(item['command']) for item in receipt.get('context', {}).get('supplemental_checks', [])
                    if 'git_tree' in item}
        return any(item['command'] in commands and item['status'] != 'passed'
                   for item in receipt.get('checks', []))

    def _save_candidate_approval(self, worker, reviewer):
        receipt = worker.watcher_result.get('candidate_checks')
        if receipt and self._uses_candidate_checks(worker):
            reviewer.watcher_result['candidate_approval'] = {
                'checks_digest':receipt['digest'], 'context':receipt['context'], 'review':reviewer.verdict.to_dict()}

    def _candidate_approval(self, record, worker):
        approval = self._verified_candidate_approval(record, worker, self._candidate_check_context(worker))
        if (not approval or workspace_fingerprint(self.config.cwd,ignore_dir=self.run_dir) != worker.tree
                or self._pending_directions()):
            return None
        return approval

    def _verified_candidate_approval(self, record, worker, context):
        approval = record.watcher_result.get('candidate_approval')
        receipt = worker.watcher_result.get('candidate_checks')
        if (not isinstance(approval,dict) or approval.get('invalidated') or not isinstance(approval.get('review'),dict)
                or not candidate_checks.valid(receipt,self.run_dir,context)
                or approval.get('context') != receipt['context'] or approval.get('checks_digest') != receipt['digest']):
            return None
        value = parse_verdict(json.dumps(approval['review']),function_gate=self._function_gate)
        return value if (not value.parse_error and (self._review_approved(value) or value.task_status=='accepted')
                         and self._cached_function_report_valid(value)) else None

    def _cached_function_report_valid(self, review):
        return not self.config.function_dispatch or not self._function_reviewer_report_errors(review)

    def _acceptance_commands(self, final, module_ids, function_commands=None, *, task=None):
        commands = list(self.config.checks) if final or self.config.workflow == 'review-first' else []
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
        if task['delivery_scope'] != 'function' or task.get('kind') == 'verification':
            fixed = self._acceptance_commands(final, modules, task=task)
        else:
            fixed = []
        if task['delivery_scope'] != 'function':
            return fixed
        catalog = self._function_check_catalog(task)
        return list(dict.fromkeys([*(catalog[key] for key in task['check_ids']),
                                    *self._local_test_commands(task['test_files']), *fixed]))

    def _dispatch_input_pairs(self, task):
        policy = self.config.quality_policy
        pairs = [(task['id'], name) for name in policy.get('assignment_inputs', {}).get(task['id'], [])]
        bindings = policy.get('check_inputs', {})
        if bindings:
            try:
                commands = self._assignment_check_commands(task)
            except KeyError:
                commands = []  # The dispatch validator reports unknown check IDs.
            for key, paths in bindings.items():
                index = int(key.split(':')[1]) - 1
                if self.config.checks[index] in commands:
                    pairs.extend((key, name) for name in paths)
        return pairs

    def _missing_dispatch_inputs(self, task, *, candidate_only=False):
        pairs = [(key, entry) for key, entry in self._dispatch_input_pairs(task)
                 if not candidate_only or isinstance(entry, dict)]
        unavailable = dispatch_inputs.missing(self.config.cwd, [value for _, value in pairs], run=self.run_dir)
        return [(key, name) for key, name in pairs if name in unavailable]

    def _candidate_input_wait(self, task=None):
        task = task or self.function_tasks.current
        if self._function_gate and task:
            missing = self._missing_dispatch_inputs(task, candidate_only=True)
            if missing:
                return self._wait_for_dispatch_inputs(task, missing)
        return ''

    def _wait_for_dispatch_inputs(self, task, missing):
        labels = '、'.join(f'{key} {value["path"] if isinstance(value, dict) else value}' for key, value in missing)
        summary = f'派单 {task["id"]} 的验收检查缺少工作区输入。{labels}。输入就绪后可继续执行。'
        if any(isinstance(value, dict) for _, value in missing):
            summary += '环境准备回执须由获准执行方签名，并与当前候选、资源和有效期相符。'
        self._write_dispatch_input_wait(task, [value for _, value in self._dispatch_input_pairs(task)], summary)
        return summary

    def _write_dispatch_input_wait(self, task, inputs, summary='', *, delivery=False):
        name = dispatch_inputs.DELIVERY_WAIT_FILE if delivery else dispatch_inputs.WAIT_FILE
        write_json(self.run_dir / name, {
            'binding': dispatch_inputs.binding(task, self.config.cwd, self.config.checks,
                                               self.config.quality_policy, self._dispatch_directions),
            'inputs': inputs, 'summary': summary,
        }, durable=True)

    def _delivery_checks(self, index: int, verdict: Verdict, *, final: bool = True, expected_tree: str = "",
                         module_ids: set[str] | None = None, function_commands: list[str] | None = None,
                         pre_review=False, reusable=None, prior_results=(), retained=None, log_attempt=0,
                         receipt_context=None, saved_tree_results=None) -> bool:
        """Execute user-selected checks independently of the agents' claims."""
        if final and self.config.task_type == 'deployment':
            try:
                deployment.validate(self.config.cwd, self.run_dir, self.config.requirement)
            except (OSError, ValueError) as exc:
                verdict.status = 'continue'
                verdict.gaps.append('Deployment acceptance blocked: ' + str(exc))
                verdict.next_actions.append('Complete the deployment evidence report from actual remote results; preserve completed stages.')
                return False
        if self._pending_directions():
            verdict.status = 'continue'
            verdict.gaps.append('New human instructions arrived after the worker started. Implement and review them before accepting delivery.')
            return False
        before = workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
        if (pre_review and self.config.task_type == 'documentation'
                and before == snapshot_fingerprint(self.config.cwd, self._baseline_files)):
            verdict.gaps.append('No document or report was created or changed for this delivery.')
            return False
        original_review = verdict.to_dict()
        baseline_errors = self.quality.baseline_errors(self.config.cwd) if self.config.quality_policy else []
        if baseline_errors:
            verdict.status = 'continue'
            verdict.gaps.append('Protected acceptance baseline changed: ' + ', '.join(baseline_errors))
            return False
        if final and not pre_review and self.quality.config.get('requirements'):
            worker = next((r.verdict for r in reversed(self._records) if r.role == 'worker'), verdict)
            rows, coverage_errors = self.quality.coverage(self.config.cwd, self.modules, worker, verdict)
            write_json(self.run_dir / 'requirement-coverage.json', {'tree': before, 'requirements': rows,
                       'errors': coverage_errors, 'complete': not coverage_errors, 'at': now()}, durable=True)
            if coverage_errors:
                verdict.status = 'continue'
                verdict.gaps.extend(coverage_errors)
                return False
        # Candidate verification itself consumes the cumulative budget. Expire
        # here, before the check loop, so a late fingerprint cannot launch work.
        self._process_control(active=True)
        if not self._stop and not self._stop_requested:
            try:
                self._check_budget()
            except BudgetExceeded as exc:
                self._stop = True
                self._stop_reason = str(exc)
                verdict.status = "continue"
                verdict.gaps.append("Acceptance not started: " + str(exc) + ".")
                self._write_acceptance_snapshot(index, before, final, [], verdict.gaps, True, False)
                raise
        if self._stop or self._stop_requested:
            verdict.status = "continue"
            reason = self._stop_reason or "stop requested"
            verdict.gaps.append("Acceptance not started: " + reason + ".")
            self._write_acceptance_snapshot(index, before, final, [], verdict.gaps, True, False)
            return False
        if expected_tree and before != expected_tree:
            self.modules.invalidate(before)
            self.audit.invalidate(before)
            verdict.status = "continue"
            verdict.gaps.append("Workspace changed after the conclusion; acceptance evidence is stale. Review the current source again.")
            self._event("stale_evidence", expected=expected_tree, actual=before)
            return False
        # Module acceptance uses the same fixed commands as final delivery.
        # Agent-supplied module checks stay forbidden; only the saved user plan is appended.
        # Review-first module delivery must run the saved fixed checks. Legacy
        # module milestones keep the previous contract: user checks run only on
        # final requirement delivery, never because a module was accepted.
        commands = self._acceptance_commands(final, verdict.module_ids if module_ids is None else module_ids, function_commands)
        failures = []
        check_results = list(prior_results)
        budget_stop = None
        replacements = candidate_checks.publication_commands(receipt_context or {})
        required_environment = {}
        for key, paths in self.config.quality_policy.get('check_environment_evidence', {}).items():
            original = self.config.checks[int(key.split(':')[1]) - 1]
            bound_commands = {replacements.get(original, original)}
            bound_commands.update(row['command'] for row in (receipt_context or {}).get('supplemental_checks', ())
                                  if row.get('check_id') == key)
            for command in bound_commands:
                required_environment.setdefault(command, set()).update(paths)
        for number, command in enumerate(dict.fromkeys(commands), 1):
            if number <= len(prior_results):
                continue
            # Read stop and the cumulative budget before Popen. A fingerprint
            # wait or a control.json stop must not launch a check that can finish
            # before the in-process should_stop poll notices.
            self._process_control(active=True)
            if not self._stop and not self._stop_requested:
                try:
                    self._check_budget()
                except BudgetExceeded as exc:
                    self._stop = True
                    self._stop_reason = str(exc)
                    budget_stop = exc
            if self._stop or self._stop_requested or budget_stop:
                verdict.status = "continue"
                reason = self._stop_reason or 'stop requested'
                failures.append('Acceptance not started: ' + reason + '.')
                self._write_acceptance_snapshot(index, before, final, check_results, failures, True, False)
                if budget_stop:
                    verdict.gaps.extend(failures)
                    raise budget_stop
                return False
            if retained and command in retained:
                check_results.append(retained[command])
                continue
            if saved_tree_results and command in saved_tree_results and command not in required_environment:
                from auto_monitor.saved_tree_recovery import reuse_check

                saved = reuse_check(self.run_dir, saved_tree_results[command], command, index, number, log_attempt)
                if saved:
                    check_results.append(saved)
                    self._progress_reset |= self.quality.check_result(command, True)
                    self._event('saved_tree_check_reused', round=index, tree=before, log=saved['log'],
                                source=saved['reused_from'])
                    self._write_acceptance_snapshot(index, before, final, check_results, failures, True, False)
                    continue
            if (reusable and command not in required_environment
                    and self._reuse_local_check(index, number, command, reusable.get(command), before, check_results)):
                self._progress_reset |= self.quality.check_result(command, True)
                self._write_acceptance_snapshot(index, before, final, check_results, failures, True, False)
                continue
            self._beat(f"round {index}: acceptance check {number}")
            completed = False
            live_check = LiveOutput(self.run_dir, 'check', index, '验收检查')
            live_check.emit({'kind': 'command', 'text': redact(command), 'status': 'running'})
            result = None
            source_alias = None
            check_started = time.monotonic()
            try:
                argv = ["sh", "-c", command]
                if command in getattr(self, '_check_aliases', {}):
                    check_id, label = self._check_aliases[command]
                    source_alias = check_environment.source_root(self.run_dir, self.config.cwd, check_id, label)
                    argv = ["env", f"FRONTEND_ROOT={source_alias}", *argv]
                if 'database' in required_environment.get(command, ()):
                    argv = ['env', 'RUST_TEST_NOCAPTURE=1', 'AUTO_MONITER_CAPTURE_DATABASE=1', *argv]
                result = self._run_command(
                    PreparedCommand(argv), self.config.cwd,
                    timeout_s=self.config.check_timeout_s,
                    detect_input_requests=False,
                    should_stop=self._should_stop, on_child=self._remember_child,
                    max_output_bytes=self.config.max_output_bytes,
                    memory_bytes=self.config.memory_bytes, file_bytes=self.config.file_bytes,
                    heartbeat=self._heartbeat, heartbeat_note=f"round {index}: acceptance check {number}",
                    on_output=live_check.feed,
                )
                check_elapsed = time.monotonic() - check_started
                completed = True
            finally:
                live_check.close()
                self._forget_child(completed=completed)
                if result is not None:
                    path = self._record_check_result(index, number, command, result, before, final, check_results, failures, verdict,
                                                     **({'required_environment': sorted(required_environment[command])}
                                                        if command in required_environment else {}),
                                                     **({'source_alias': source_alias} if source_alias is not None else {}),
                                                     **({'log_attempt': log_attempt} if log_attempt else {}))
                    self._record_stage_elapsed('checks', check_elapsed)
            if result is None:
                self._write_acceptance_snapshot(index, before, final, check_results, failures, True, False)
                raise
            try:
                self._check_budget()
            except BudgetExceeded as exc:
                budget_stop = exc
                failures.append('Acceptance interrupted: ' + str(exc) + '. See ' + path.name + '.')
                break
            if check_results[-1]['status'] == 'environment_unavailable':
                self._stop = True
                self._stop_reason = 'Acceptance environment unavailable; prepare dependencies before resuming. See ' + path.name
                failures.append(self._stop_reason)
                break
            self._progress_reset |= self.quality.check_result(command, check_results[-1]['status'] == 'passed')
        after = workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
        published_source_changed = after == before and self._checks_changed_published_source(before)
        if published_source_changed:
            # A fixed check can restore tracked bytes to the last published
            # content. The workspace hash is then unchanged, but the reviewed
            # candidate is no longer what publication would commit.
            after = before + ':check-source'
        if after != before:
            self.modules.invalidate(after)
            self.audit.invalidate(after)
            failures.append("Acceptance commands changed workspace source content. Previous review and evidence are stale; review the new content before accepting.")
        if (not pre_review and failures and check_results and (self.config.function_dispatch or
                check_results[-1]['status'] == 'environment_unavailable'
                and not any(c['status'] not in ('passed', 'environment_unavailable') for c in check_results))
                and after == before and not self._pending_directions()):
            record = next((r for r in reversed(self._records) if r.role == 'reviewer' and r.index == index), None)
            if record is not None:
                record.watcher_result['check_retry'] = {
                    'tree': before, 'review': original_review, 'provider_config': self._provider_config(),
                    'reviewer_model': self._reviewer_model(), 'task': self.function_tasks.current,
                    'direction_ids': list(self._direction_ids['reviewer'])}
        self._write_acceptance_snapshot(index, before, final, check_results, failures, bool(self._stop or budget_stop), after != before)
        if budget_stop:
            verdict.status = "continue"
            verdict.gaps.extend(failures)
            raise budget_stop
        if failures:
            verdict.status = "continue"
            verdict.gaps.extend(failures)
            verdict.next_actions.append("Fix the failed acceptance checks. Do not weaken or bypass their assertions; the monitor will rerun them before delivery.")
            return False
        self._delivery_tree = before
        if self._pending_directions():
            verdict.status = 'continue'
            verdict.next_actions.append('Read the new human instructions before the next delivery attempt.')
            return False
        if final and not pre_review:
            context = {**(receipt_context or {}), 'round': index, 'tree': before, 'final': True, 'commands': commands}
            if self.config.task_type == 'deployment':
                context['deployment_evidence'] = deployment.fingerprint(self.config.cwd, self.run_dir, self.config.requirement)
            self._final_check_receipt = candidate_checks.create(self.run_dir, context, {'checks': check_results}, True)
        return not self._stop

    def _checks_changed_published_source(self, before: str) -> bool:
        history = getattr(self, 'git_history', None)
        candidate = (getattr(history, 'candidate', {}) or {}).get('commit')
        if not history or not getattr(history, 'business_commits', False) or not candidate or candidate == before:
            return False
        try:
            current = history._tree()
        except (OSError, GitHistoryError, ValueError):
            return True
        # Compare content trees. An unchanged candidate hash means the check
        # did not rewrite tracked source, even when the index still holds an
        # unrelated staged path.
        return current != candidate

    def _record_check_result(self, index, number, command, result, before, final, check_results, failures, verdict, *,
                             source_alias=None, log_attempt=0, required_environment=()):
        attempt = f'-attempt-{log_attempt:03d}' if log_attempt else ''
        path = self.run_dir / f"{index:03d}-check-{number:02d}{attempt}.log"
        environment = f"FRONTEND_ROOT={source_alias}\ncwd={self.config.cwd}\n" if source_alias else ''
        runner = check_git_tree.registered_runner(self.config.cwd, command)
        if runner and runner.git_tree and (runner.test_blob or required_environment):
            stdout, stderr = redact(result.stdout), redact(result.stderr)
        else:
            stdout = clipped(redact(result.stdout[-16000:]), 16000)
            stderr = clipped(redact(result.stderr[-8000:]), 8000)
        path.write_text(
            f"$ {redact(command)}\nexit={result.exit_code} timed_out={result.timed_out} interruption={result.interruption or '-'}\n"
            + environment + stdout + "\n" + stderr, encoding="utf-8",
        )
        status = check_outcome(result)
        if status == 'passed' and required_environment:
            problems = check_git_tree.environment_problems(stdout, runner.git_tree if runner else [], required_environment)
            if problems:
                status = 'evidence_missing'
                failures.append('验收检查已执行，但缺少必采证据。' + '；'.join(problems) + f'。请查看 {path.name}。')
        if result.exit_code or result.timed_out or result.interruption:
            failures.append(f"Acceptance check failed: {command} (exit={result.exit_code}, interruption={result.interruption or '-'}). See {path}.")
            verdict.evidence.append(clipped((result.stderr or result.stdout)[-2000:], 2000))
        self.log(f"acceptance check {number}: {status}")
        self._event("check_finished", command=command, exit=result.exit_code, tree=before, status=status)
        check_results.append({'command':redact(command),'status':status,'exit_code':result.exit_code,'at':now(),
                              'timed_out':bool(result.timed_out),'interruption':result.interruption or '','log':path.name})
        self._write_acceptance_snapshot(index, before, final, check_results, failures, True, False)
        return path

    def _write_acceptance_snapshot(self, index, tree, final, check_results, failures, incomplete, source_changed):
        complete = bool(check_results) and not failures and not incomplete and not source_changed and all(
            item.get('status') == 'passed' for item in check_results)
        write_json(self.run_dir/'acceptance-results.json', {
            'round':index,'tree':tree,'scope':'requirement' if final else 'module',
            'checks':check_results,
            'complete':complete,
            'source_changed':source_changed,
            'note':'This is a check snapshot, not final delivery approval. Unexecuted behavior remains unverified.'}, durable=True)
        if not incomplete and check_results:
            task = self.function_tasks.current or {}
            self._event('acceptance_checks_concluded', round=index, status='passed' if complete else 'failed',
                        total=len(check_results), passed=sum(item.get('status') == 'passed' for item in check_results),
                        source_changed=source_changed, task_id=task.get('id', ''), tree=tree)

    def _scope_replan_candidate(self, records):
        """Route a verified out-of-scope submission to planning."""
        task = self.function_tasks.current
        if (not self._function_gate or not task or task.get('kind') in ('integration', 'verification')
                or self._pending_directions()
                or self.project and (self.project.needs_review or self._project_replan)):
            return None
        latest = next((r for r in reversed(records) if r.role == 'worker' and r.verdict.task_id == task['id']), None)
        if not latest or latest.verdict.task_status != 'done' or latest.failure or latest.interruption or latest.exit_code or latest.timed_out:
            return None
        receipt = latest.watcher_result.get('candidate_checks', {})
        gaps = receipt.get('scope_gaps', [])
        if not gaps or any(not gap.startswith(('Restore changes outside this assignment: ',
                                               'Restore edits outside the assigned function: ')) for gap in gaps):
            return None
        if workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != latest.tree:
            return None
        return latest if candidate_checks.valid(receipt, self.run_dir, self._candidate_check_context(latest)) else None

    def _pending_review(self, records):
        """Resume an exact submitted candidate after review transport/format failure."""
        if self.config.workflow != 'review-first' or self.config.no_review or self._pending_directions():
            return None
        if isinstance(self.git_history, ApprovedHistory) and not self.git_history.candidate:
            return None
        if self._function_gate and not self._verification_only():
            tree = workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
            if parked := self._parked_implementation_candidate(records, tree):
                return parked
        worker = next((r for r in reversed(records) if r.role == 'worker'), None)
        if not worker:
            return None
        task = self.function_tasks.current
        if (self._function_gate and task and worker.verdict.task_id != task['id'] and records
                and records[-1].role == 'reviewer' and records[-1].failure.startswith('invalid conclusion:')):
            prior = next((row for row in reversed(records) if row.role == 'worker'
                          and row.index == records[-1].index and row.verdict.task_id == task['id']), None)
            receipt = prior.watcher_result.get('candidate_checks') if prior else None
            if (receipt and receipt.get('passed') and prior.tree == records[-1].tree
                    and candidate_checks.valid(receipt, self.run_dir, self._candidate_check_context(prior))):
                worker = prior
        route = worker.watcher_result.get('referee_route', {})
        history_candidate = getattr(self.git_history, 'candidate', {})
        if (history_candidate.get('round') == worker.index and history_candidate.get('publication_conflict')
                and not (worker.failure or worker.interruption or worker.timed_out or worker.exit_code)
                and worker.verdict.task_id == (self.function_tasks.current or {}).get('id')
                and workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) == worker.tree):
            from auto_monitor.publication_merge import pending_resolution

            try:
                if pending_resolution(self.run_dir, history_candidate):
                    return worker
            except (OSError, ValueError):
                pass
        if route.get('action') == 'retry_worker' and route.get('tree') == worker.tree:
            return None
        task = self.function_tasks.current
        prior_task = worker.watcher_result.get('candidate_checks', {}).get('context', {}).get('task') or {}
        if (self._verification_only() and task['delivery_scope'] == 'function'
                and prior_task.get('id') == task['id'] and prior_task.get('delivery_scope') != 'function'):
            return None  # Recheck an assignment that was separated from module delivery.
        if (self.config.function_dispatch and task and task['delivery_scope'] == 'requirement'
                and len(self.modules.items) > 1 and worker.verdict.task_id == task['id']
                and worker.verdict.task_status == 'done' and worker.verdict.module_ids == [task['module_id']]
                and not (worker.failure or worker.interruption or worker.exit_code or worker.timed_out)
                and not worker.watcher_result.get('worker_report')
                and workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) == worker.tree):
            original = worker.verdict.to_dict()
            errors = self._validate_function_worker(worker.verdict)
            worker.watcher_result['worker_report'] = {
                'status':'pending', 'task':task, 'original':original, 'errors':errors}
            self._event('final_module_report_migration', round=worker.index, task_id=task['id'])
            return worker
        recovered = self._recover_function_submission(worker)
        if recovered:
            return worker
        report = worker.watcher_result.get('worker_report', {})
        if (report.get('status') in ('pending', 'attempted', 'rejected')
                and report.get('task') == self.function_tasks.current
                and workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) == worker.tree):
            return worker
        module_report = worker.watcher_result.get('module_report', {})
        if (module_report.get('status') in ('attempted', 'rejected')
                and workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) == worker.tree):
            # Resuming an exhausted report correction is not authorization to
            # repeat implementation. Preserve the candidate until input changes.
            return worker
        if worker.failure or worker.interruption:
            return None
        if (worker.watcher_result.get('review_before_cleanup')
                and workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) == worker.tree
                and (not self.config.function_dispatch or self.function_tasks.current
                     and self.function_tasks.current['id'] == worker.verdict.task_id)):
            return worker
        from auto_monitor.referee import LOCAL_CHECK_ACTIONS

        if (route.get('action') in LOCAL_CHECK_ACTIONS | {'retry_reviewer'} and route.get('tree') == worker.tree
                and workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) == worker.tree
                and (not self.config.function_dispatch or self.function_tasks.current
                     and self.function_tasks.current['id'] == worker.verdict.task_id)):
            return worker
        rescope = worker.watcher_result.get('scope_replan', {})
        if (rescope.get('pending') and rescope.get('task') == self.function_tasks.current
                and worker.tree == workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
                and not self._function_scope_problems()):
            rescope['pending'] = False
            return worker  # Checks and independent review must run under the new manifest.
        review = next((r for r in reversed(records) if r.role == 'reviewer' and r.index == worker.index), None)
        if (not self.config.function_dispatch and worker.verdict.scope == 'module'
                and review and review.delivery.get('status') == 'accepted'):
            # An accepted module's cached approval is not an unfinished review.
            # Move to the next worker/final handoff instead of replaying and
            # rejecting that same module for having no newly accepted modules.
            return None
        if review and review.watcher_result.get('function_gate') == 'repair' and not self._check_retry_review(review):
            # Older monitors mislabeled failed checks as implementation repair.
            # Keep the submitted worker candidate, but obtain a fresh review:
            # no saved provider/direction context exists for reusing approval.
            reasons = review.watcher_result.get('reasons', [])
            if not reasons or any(not reason.startswith('Acceptance check failed: ') for reason in reasons):
                return None
        invalid_repair = bool(review and self._verification_only()
                              and review.verdict.task_status == 'changes_required' and review.verdict.next_task
                              and self._function_reviewer_report_errors(review.verdict))
        rejected_audit = bool(review and (invalid_repair or review.watcher_result.get('status') in {'rejected','blocked'}
                                         or review.failure or review.interruption or review.verdict.parse_error
                                         or self._check_retry_review(review)))
        function_ready = bool(self.config.function_dispatch and self.function_tasks.current
                              and self.function_tasks.current['id'] == worker.verdict.task_id
                              and worker.verdict.task_status == 'done')
        if self.config.function_dispatch and (not self.function_tasks.current
                or worker.verdict.task_id != self.function_tasks.current['id']):
            return None
        pending_handoff = bool(review and (review.watcher_result.get('pending_local_checks')
                                           or review.watcher_result.get('pending_verification_handoff')))
        receipt = worker.watcher_result.get('candidate_checks') or {}
        waiting_for_review = bool(not review and worker.verdict.blockers and self._uses_candidate_checks(worker)
                                  and receipt.get('source_changed') is False
                                  and candidate_checks.valid(receipt, self.run_dir, self._candidate_check_context(worker)))
        if not (_accepted(worker.verdict) or rejected_audit or function_ready or pending_handoff or waiting_for_review):
            return None
        publication = getattr(self.git_history, 'last_business_commit', {})
        published = publication.get('round') == worker.index and publication.get('candidate_tree') == self.git_history.candidate.get('commit') if publication else False
        ready = self._saved_approval(worker.index, worker.tree)
        delivered_ids = set(worker.verdict.module_ids)
        if review:
            delivered_ids.intersection_update(review.verdict.module_ids)
        if published and delivered_ids and all(self.modules.items.get(k, {}).get('status') == 'accepted' for k in delivered_ids):
            return None
        if review and not (review.failure or review.interruption or review.verdict.parse_error
                           or pending_handoff or rejected_audit or published or ready):
            return None
        if workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != worker.tree:
            return None
        return worker

    def _stage_saved_candidate_review(self, records):
        """Reopen only a checked, unchanged candidate while retaining the pending replan."""
        task = self.function_tasks.current
        if (not self._function_gate or not self._referee_replan or not task
                or task['delivery_scope'] != 'function' or self._business_head_changed()
                or self._assignment_repository_conflict(task)
                or self.project and (self.project.needs_review or self._project_replan)):
            raise ValueError('当前派单不符合原候选补审条件。')
        worker = next((record for record in reversed(records) if record.role == 'worker'), None)
        receipt = worker.watcher_result.get('candidate_checks', {}) if worker else {}
        old = receipt.get('context')
        if (not worker or worker.index != self.config.review_saved_round
                or worker.verdict.task_id != task['id'] or worker.exit_code or worker.timed_out
                or not self._uses_candidate_checks(worker)
                or worker.tree != workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
                or not receipt.get('passed') or not candidate_checks.valid(receipt, self.run_dir, old)):
            raise ValueError('候选或原检查回执已变化，请核对轮次、工作树和原始日志。')
        context = self._candidate_check_context(worker)
        directions = self.directions.messages()
        if ({**context, 'direction_ids': old.get('direction_ids')} != old
                or old.get('direction_ids') != self._dispatch_directions
                or context['direction_ids'] != [item['id'] for item in directions]
                or isinstance(self.git_history, ApprovedHistory)
                and self.git_history.candidate.get('round') != worker.index):
            raise ValueError('当前派单、验收配置或保存的发布候选与原回执不一致。')
        self.requirements_review = self._approved_brief_for_candidate_review()
        self._deferred_replan = self._replan_binding(task, directions)
        self._event('saved_candidate_review_requested', round=worker.index, task_id=task['id'], tree=worker.tree)
        return worker

    def _approved_brief_for_candidate_review(self):
        brief = self.requirements_review
        if brief.get('status') != 'ready':
            saved = self.run_dir / 'reviewed-requirement.json'
            brief = requirement_context.read(saved) if saved.is_file() and not saved.is_symlink() else {}
        if (brief.get('status') != 'ready' or brief.get('cycle') != len(self.requirement_cycles) + 1
                or brief.get('original_sha256') != requirements_review.requirement_hash(self.config.requirement)):
            brief = self._recover_approved_function_brief(self.function_tasks.current)
        if not brief:
            raise ValueError('缺少与当前派单对应的已批准需求。')
        requirements_review.parse(json.dumps({key: brief.get(key) for key in requirements_review.SCHEMA['required']}))
        return brief

    def _recover_function_submission(self, record):
        """Recover a legacy report downgrade once; the reviewer still decides acceptance."""
        task = self.function_tasks.current
        if (not self.config.function_dispatch or not task or record.interruption
                or record.exit_code or record.timed_out
                or record.watcher_result.get('submission_recovered')
                or workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir) != record.tree):
            return False
        pending_report = record.watcher_result.get('worker_report', {})
        if record.verdict.task_status != 'incomplete' and not pending_report:
            return False
        if not pending_report and not any(
                gap == 'Report only the dispatched function with its exact task ID and verified completion evidence.'
                or gap.startswith('Function completion report rejected:') for gap in record.verdict.gaps):
            return False
        source = pending_report.get('original')
        if not isinstance(source, dict):
            path = self.run_dir / f'{record.index:03d}-worker-text.md'
            if path.is_symlink() or not path.is_file() or path.stat().st_size > 1024*1024:
                return False
            raw = path.read_text(encoding='utf-8')
        else:
            raw = json.dumps(source, ensure_ascii=False)
        verdict = parse_verdict(raw, function_gate=self._function_gate, worker_submission=True)
        if verdict.task_status != 'done' or self._validate_function_worker(verdict):
            return False
        record.watcher_result['submission_recovered'] = {
            'previous': record.verdict.to_dict(), 'tree': record.tree,
            'reason': 'Report annotations require independent assessment, not another worker submission.'}
        if pending_report:
            pending_report['status'] = 'review_pending'
        record.failure = ''
        record.verdict = verdict
        self._event('function_submission_recovered', round=record.index, task_id=task['id'])
        return True

    def _check_retry_review(self, record):
        if record.watcher_result.get('candidate_approval'):
            worker = next((item for item in reversed(self._records)
                           if item.role=='worker' and item.index==record.index),None)
            return self._candidate_approval(record,worker) if worker else None
        retry = record.watcher_result.get('check_retry')
        if not isinstance(retry, dict):
            return self._scope_retry_review(record)
        if (not isinstance(retry, dict) or self._pending_directions()
                or retry.get('tree') != record.tree
                or retry.get('tree') != workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
                or retry.get('provider_config') != self._provider_config()
                or retry.get('reviewer_model') != self._reviewer_model()
                or retry.get('task') != self.function_tasks.current
                or retry.get('direction_ids') != [m['id'] for m in self.directions.messages()]):
            return None
        value = retry.get('review')
        if not isinstance(value, dict):
            return None
        review = parse_verdict(json.dumps(value), function_gate=self._function_gate)
        if (review.parse_error or not (self._review_approved(review) or review.task_status == 'accepted')
                or not self._cached_function_report_valid(review)):
            return None
        return review

    def _scope_retry_review(self, record):
        """Reuse an unchanged approval after correcting a function locator failure."""
        reasons = record.watcher_result.get('reasons', [])
        if (record.watcher_result.get('function_gate') != 'repair' or not reasons
                or any(not reason.startswith('Implement or change the assigned function: ') for reason in reasons)
                or self._pending_directions() or not self.function_tasks.current
                or record.verdict.task_id != self.function_tasks.current['id']
                or record.tree != workspace_fingerprint(self.config.cwd, ignore_dir=self.run_dir)
                or self._function_scope_problems()):
            return None
        path = self.run_dir/f'{record.index:03d}-reviewer-text.md'
        if path.is_symlink() or not path.is_file() or path.stat().st_size > 1024*1024:
            return None
        review = parse_verdict(path.read_text(encoding='utf-8'), function_gate=self._function_gate)
        if (review.parse_error or review.task_status != 'accepted' or review.task_id != record.verdict.task_id
                or review.gaps or review.blockers or review.next_actions):
            return None
        if not self._cached_function_report_valid(review):
            return None
        self._event('function_scope_review_reused', round=record.index, task_id=review.task_id)
        return review

    def _saved_approval(self, index, tree):
        path = self.run_dir / 'approval-ready.json'
        if (not getattr(self.git_history, 'business_commits', False) or not path.is_file()
                or path.is_symlink() or path.stat().st_size > 512*1024):
            return None
        value = json.loads(path.read_text(encoding='utf-8'))
        if (value.get('round') != index or value.get('tree') != tree
                or value.get('candidate_tree') != self.git_history.candidate.get('commit')
                or value.get('business_head') != self.git_history.business_head):
            return None
        return value

    def _previous_handoff_approval(self, reviewer, worker, tree):
        """Recover a saved approval rejected solely by the former file-citation rule."""
        result = reviewer.watcher_result
        receipt = worker.watcher_result.get('candidate_checks')
        reasons = result.get('reasons', [])
        if (result.get('status') != 'rejected' or not reasons or any(
                not reason.startswith('worker must cite every changed assignment file; missing: ')
                for reason in reasons)
                or reviewer.failure or reviewer.interruption or reviewer.exit_code or reviewer.timed_out
                or reviewer.tree != worker.tree or tree != worker.tree or self._pending_directions()
                or not candidate_checks.valid(receipt, self.run_dir, self._candidate_check_context(worker))
                or not receipt['passed']):
            return None
        from dataclasses import replace
        review = replace(reviewer.verdict, status=reviewer.reported_status or reviewer.verdict.status)
        if review.task_status == 'accepted' and self._cached_function_report_valid(review):
            self._direction_ids['reviewer'] = list(receipt['context']['direction_ids'])
            return review
        return None
