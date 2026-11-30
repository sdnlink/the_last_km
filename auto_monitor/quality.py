"""Monitor-owned requirements, immutable test baselines and verified progress."""
import copy
import fnmatch
import json
import shlex
import re
from pathlib import Path

from auto_monitor.workspace import file_snapshot


DEFAULTS = {'protect_tests': True, 'verified_progress': True, 'no_progress_limit': 12,
            'review_interval_s': 600, 'review_changed_files': 20, 'blocked_review_limit': 3,
            'requirements': [], 'validation_paths': [], 'review_tools': 'provider',
            'max_tokens': 0, 'max_cost_usd': 0, 'network_retry_s': 120}


def policy(value):
    if not isinstance(value, dict) or set(value) - (DEFAULTS.keys() | {
            'integration_scopes', 'check_inputs', 'assignment_inputs', 'operator_preflights',
            'recovery_reserve_calls', 'referee_transport_fallback', 'reusable_check_ids', 'check_environment_evidence'}):
        raise ValueError('Unknown or invalid quality policy field')
    result = {**DEFAULTS, **value}
    if len(json.dumps(result, ensure_ascii=False).encode()) > 128 * 1024:
        raise ValueError('Quality policy exceeds 128 KiB')
    for key in ('protect_tests', 'verified_progress'):
        if type(result[key]) is not bool:
            raise ValueError(key + ' must be boolean')
    for key in ('no_progress_limit', 'review_interval_s', 'review_changed_files', 'blocked_review_limit', 'max_tokens', 'network_retry_s'):
        if type(result[key]) is not int or not 0 <= result[key] <= 10**12:
            raise ValueError(key + ' must be a nonnegative integer')
    reserve = result.get('recovery_reserve_calls', 0)
    if type(reserve) is not int or not 0 <= reserve <= 100:
        raise ValueError('裁判预留调用次数须在 0 至 100 之间。')
    if type(result.get('referee_transport_fallback', False)) is not bool:
        raise ValueError('裁判备用执行器设置须为布尔值。')
    reusable = result.get('reusable_check_ids', [])
    if (not isinstance(reusable, list) or len(reusable) > 30
            or any(not isinstance(key, str) or not re.fullmatch(r'(?:check|regression|auto):[1-9][0-9]{0,3}', key)
                   for key in reusable)
            or len(set(reusable)) != len(reusable)):
        raise ValueError('可复用检查须填写互不重复的已批准检查编号。')
    evidence = result.get('check_environment_evidence', {})
    if (not isinstance(evidence, dict) or len(evidence) > 100
            or any(not isinstance(key, str) or not re.fullmatch(r'check:[1-9][0-9]{0,3}', key) or not isinstance(names, list)
                   or not 1 <= len(names) <= 3 or any(name not in ('project', 'temporary', 'database') for name in names)
                   or len(set(names)) != len(names) for key, names in evidence.items())):
        raise ValueError('运行环境证据须绑定固定检查编号和所需路径类型 project、temporary 或 database。')
    cost = result['max_cost_usd']
    if type(cost) not in (int, float) or not 0 <= cost <= 10**9:
        raise ValueError('max_cost_usd must be finite and nonnegative')
    if result['review_tools'] not in ('provider', 'files_only'):
        raise ValueError('review_tools must be provider or files_only')
    paths = result['validation_paths']
    if not isinstance(paths, list) or len(paths) > 100:
        raise ValueError('validation_paths must be a bounded list')
    for path in paths:
        relative_path(path)
    requirements = result['requirements']
    if not isinstance(requirements, list) or len(requirements) > 200:
        raise ValueError('requirements must be a list with at most 200 entries')
    seen = set()
    for req in requirements:
        if (not isinstance(req, dict) or set(req) != {'id', 'text', 'module_ids', 'evidence_paths'}
                or not isinstance(req['id'], str) or not 1 <= len(req['id']) <= 64
                or req['id'] in seen or not isinstance(req['text'], str) or not 1 <= len(req['text']) <= 2000):
            raise ValueError('Each unique requirement needs id, text, module_ids and evidence_paths')
        for key in ('module_ids', 'evidence_paths'):
            if (not isinstance(req[key], list) or not 1 <= len(req[key]) <= 30
                    or any(not isinstance(v, str) or not v for v in req[key])):
                raise ValueError('Requirement needs nonempty module_ids and evidence_paths')
        for path in req['evidence_paths']:
            relative_path(path)
        seen.add(req['id'])
    if 'check_inputs' in result:
        inputs = result['check_inputs']
        if (not isinstance(inputs, dict) or len(inputs) > 100
                or any(not isinstance(key, str) or not re.fullmatch(r'check:[1-9][0-9]{0,3}', key)
                       for key in inputs)):
            raise ValueError('检查输入须按固定检查编号配置，例如 check:1。')
        for paths in inputs.values():
            if not isinstance(paths, list) or not 1 <= len(paths) <= 30:
                raise ValueError('每项检查输入须列出 1 至 30 个工作区内的路径。')
            for path in paths:
                relative_path(path)
                if len(path) > 2000 or not Path(path).parts:
                    raise ValueError('检查输入须指向工作区内的具体路径。')
    if 'assignment_inputs' in result:
        from auto_monitor.function_tasks import identifier
        inputs = result['assignment_inputs']
        if not isinstance(inputs, dict) or len(inputs) > 100 or not all(identifier(key) for key in inputs):
            raise ValueError('派单输入须按有效的派单编号配置。')
        for paths in inputs.values():
            if not isinstance(paths, list) or not 1 <= len(paths) <= 30:
                raise ValueError('每项派单输入须列出 1 至 30 个工作区内的路径。')
            for path in paths:
                if isinstance(path, dict):
                    from auto_monitor.dispatch_inputs import validate_readiness
                    validate_readiness(path)
                    continue
                relative_path(path)
                if len(path) > 2000 or not Path(path).parts:
                    raise ValueError('派单输入须指向工作区内的具体路径。')
    if 'operator_preflights' in result:
        from auto_monitor.function_tasks import identifier
        names = result['operator_preflights']
        if (not isinstance(names, list) or len(names) > 100
                or not all(identifier(name) for name in names) or len(set(names)) != len(names)):
            raise ValueError('管理端预检须使用互不重复的有效编号。')
    if 'integration_scopes' in result:
        from auto_monitor.function_tasks import identifier, validate_targets
        scopes = result['integration_scopes']
        if not isinstance(scopes, list) or len(scopes) > 32:
            raise ValueError('integration_scopes must be an array with at most 32 entries')
        seen = set()
        for scope in scopes:
            if (not isinstance(scope, dict) or set(scope) != {'id', 'module_id', 'targets', 'check_ids'}
                    or not identifier(scope['id']) or not identifier(scope['module_id']) or scope['id'] in seen):
                raise ValueError('Each integration scope requires a unique ID, module_id, targets and check_ids')
            validate_targets(scope['targets'])
            ids = scope['check_ids']
            if (not isinstance(ids, list) or not 1 <= len(ids) <= 30
                    or any(not isinstance(x, str) or not re.fullmatch(
                        r'(?:[A-Za-z0-9][A-Za-z0-9_.-]{0,63}:)?check:[1-9][0-9]{0,3}', x) for x in ids)
                    or len(set(ids)) != len(ids)):
                raise ValueError('Integration scopes require distinct approved check IDs')
            seen.add(scope['id'])
    return result


def relative_path(value):
    if not isinstance(value, str) or not value or '\0' in value or Path(value).is_absolute() or '..' in Path(value).parts:
        raise ValueError('Policy paths must stay inside the project')


def validate_check_inputs(config, checks):
    for key in {*config.get('check_inputs', {}), *config.get('check_environment_evidence', {}),
                *(key for key in config.get('reusable_check_ids', []) if key.startswith('check:'))}:
        if int(key.split(':')[1]) > len(checks):
            raise ValueError(f'检查输入绑定引用了不存在的固定检查 {key}。')


def test_asset(relative):
    p = Path(relative)
    return ((p.suffix == '.swift' and (p.stem.endswith(('Tests', 'Test'))
                or any(part.endswith('Tests') for part in p.parts[:-1])))
            or any(part.casefold() in {'tests', 'test', '__tests__', 'portabletests', '.github'} for part in p.parts)
            or p.name in {'conftest.py', 'pytest.ini', 'tox.ini', '.coveragerc', 'pyproject.toml', 'package.json', 'Makefile', '.gitignore'}
            or p.name.startswith('test_') or '.test.' in p.name or '.spec.' in p.name)


def cited(paths, entries):
    return any(re.search(r'(?<![\w./-])' + re.escape(path) + r'(?![\w./-])', entry)
               for path in paths for entry in entries)


class Quality:
    def __init__(self, config, baseline, saved=None):
        self.config = policy(config) if config else {}
        if saved is None or saved == {}:
            self.state = {'milestones': [], 'checks': {}, 'blocker_key': '', 'blocker_count': 0}
        elif isinstance(saved, dict):
            self.state = copy.deepcopy(saved)
        else:
            raise ValueError('Invalid saved quality state')
        self.baseline = baseline
        self.command_assets = set()
        if (set(self.state) != {'milestones', 'checks', 'blocker_key', 'blocker_count'}
                or not isinstance(self.state['milestones'], list) or len(self.state['milestones']) > 1000
                or any(not isinstance(k, str) for k in self.state['milestones'])
                or not isinstance(self.state['checks'], dict) or len(self.state['checks']) > 1000
                or type(self.state['blocker_count']) is not int or self.state['blocker_count'] < 0
                or not isinstance(self.state['blocker_key'], str)
                or any(not isinstance(k, str) or type(v) is not bool for k, v in self.state['checks'].items())):
            raise ValueError('Invalid saved quality state')

    def bind_checks(self, project, commands):
        for command in commands:
            try:
                tokens = shlex.split(command)
            except ValueError:
                continue
            for token in tokens:
                try:
                    path = (project / token).resolve()
                except (OSError, ValueError):
                    continue
                if path.is_relative_to(project) and str(path) in self.baseline:
                    self.command_assets.add(str(path))

    def protected(self, project):
        if not self.config:
            return {}
        selected = {}
        for name, token in self.baseline.items():
            relative = str(Path(name).relative_to(project))
            if (name in self.command_assets or self.config['protect_tests'] and test_asset(relative)
                    or any(relative == p or relative.startswith(p.rstrip('/') + '/') for p in self.config['validation_paths'])):
                selected[name] = token
        return selected

    def baseline_errors(self, project, current=None):
        current = current if current is not None else file_snapshot(project)
        from auto_monitor.workspace import _file_token
        errors = []
        for name, token in self.protected(project).items():
            observed = current.get(name)
            if observed is None:
                # A new ignore rule can hide an intact protected file from
                # workspace discovery. Verify its actual bytes and mode before
                # calling it changed; ignore configuration itself stays protected.
                path = Path(name)
                try:
                    if not any(parent.is_symlink() for parent in path.parents):
                        observed = _file_token(path)
                except OSError:
                    pass
            if observed != token:
                errors.append(str(Path(name).relative_to(project)))
        return errors

    def check_result(self, command, success):
        old = self.state['checks'].get(command)
        self.state['checks'][command] = bool(success)
        return self.milestone('check:' + command) if success and old is not True else False

    def milestone(self, key):
        if key in self.state['milestones']:
            return False
        if len(self.state['milestones']) >= 1000:
            return False
        self.state['milestones'].append(key)
        return True

    def coverage(self, project, modules, worker, reviewer):
        rows, errors = [], []
        joint = set(worker.module_ids) & set(reviewer.module_ids)
        current = file_snapshot(project)
        for req in self.config.get('requirements', []):
            start_errors = len(errors)
            missing = [key for key in req['module_ids'] if key not in modules.items or
                       not (modules.items[key]['status'] == 'accepted' or key in joint)]
            evidence = []
            for pattern in req['evidence_paths']:
                found = [str(Path(p).relative_to(project)) for p in current
                         if fnmatch.fnmatchcase(str(Path(p).relative_to(project)), pattern)
                         and Path(p).is_file()
                         and (project / Path(p).relative_to(project)).resolve().is_relative_to(project)]
                if not found:
                    errors.append(f"Requirement {req['id']} has no file evidence matching {pattern}")
                elif not (all(cited(found, v.evidence) for v in (worker, reviewer))
                          or all(modules.items.get(key, {}).get('status') == 'accepted'
                                 and cited(found, modules.items[key].get('evidence', []))
                                 for key in req['module_ids'])):
                    errors.append(f"Requirement {req['id']} lacks joint cited evidence for {pattern}")
                evidence.extend(found[:30])
            if missing:
                errors.append(f"Requirement {req['id']} has unverified modules: {', '.join(missing)}")
            rows.append({'id': req['id'], 'text': req['text'], 'module_ids': req['module_ids'],
                         'evidence': sorted(set(evidence))[:60], 'covered': len(errors) == start_errors})
        return rows, errors

    def review_blockers(self, blockers, *, key='', consecutive=True):
        key = key or (json.dumps(sorted(set(blockers)), ensure_ascii=False) if blockers else '')
        self.state['blocker_count'] = (self.state['blocker_count'] + 1
                                       if key and consecutive and key == self.state['blocker_key'] else int(bool(key)))
        self.state['blocker_key'] = key
        return bool(self.config.get('blocked_review_limit') and self.state['blocker_count'] >= self.config['blocked_review_limit'])
