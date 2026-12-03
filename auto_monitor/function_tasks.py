"""One reviewer-owned function assignment at a time, independent of module gates."""
import copy
import json
import re
from pathlib import Path
from auto_monitor.acceptance_times import parse as acceptance_time, SOURCES

IDENTIFIER_PATTERN = r'^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$'
IDENTIFIER_SCHEMA = {'type':'string','pattern':IDENTIFIER_PATTERN,
                     'description':'1-64 ASCII letters, digits, underscores, dots or hyphens; begin with a letter or digit. Example: F1.'}
IDENTIFIER_CONTRACT = ('Task id, module_id and integration_scope must use 1-64 ASCII letters, digits, '
                       'underscores, dots or hyphens, beginning with a letter or digit; for example F1 or auth-01. '
                       'Use accepted task IDs in depends_on. Colons belong to criterion/check references such as '
                       'req:1:1 or check:1; task:1 is not a valid task ID. ')

FIELDS={'id','module_id','file','symbol','objective','inputs','outputs','boundaries','verification','depends_on','delivery_scope'}
TASK_SCHEMA={'type':'object','additionalProperties':False,'properties':{
 **{k:{'type':'string'} for k in ['file','symbol','objective','inputs','outputs']},
 **{k:{'type':'array','items':{'type':'string'}} for k in ['boundaries','verification']},
 **{k:copy.deepcopy(IDENTIFIER_SCHEMA) for k in ['id','module_id']},
 'depends_on':{'type':'array','maxItems':200,'uniqueItems':True,'items':copy.deepcopy(IDENTIFIER_SCHEMA)},
 'delivery_scope':{'type':'string','enum':['function','module','requirement']}},'required':sorted(FIELDS)}
NEXT_SCHEMA={'anyOf':[{'type':'null'},TASK_SCHEMA]}
GATE_FIELDS = {'criterion_ids', 'check_ids', 'test_files'}
GATE_LIST_LIMITS = {'criterion_ids':128, 'check_ids':30, 'test_files':30}
INTEGRATION_FIELDS = {'kind', 'integration_scope', 'targets', 'atomic_reason'}
INTEGRATION_TASK_FIELDS = (FIELDS - {'file', 'symbol'}) | GATE_FIELDS | INTEGRATION_FIELDS
VERIFICATION_TASK_FIELDS = FIELDS | GATE_FIELDS | {'kind'}
MAX_INTEGRATION_TARGETS = 4
MAX_PLAN_TASKS = 200


def targets(task):
    if task.get('kind') == 'integration':
        return tuple((target['file'], target['symbol']) for target in task['targets'])
    return ((task['file'], task['symbol']),)


def documentation_edits(task):
    edits = task.get('edit_files', [])
    return (task.get('kind') not in {'verification', 'integration'} and bool(edits)
            and all(Path(name).suffix.lower() in {'.md', '.markdown', '.rst', '.adoc'} for name in edits)
            and task['file'] not in edits)


def writable_files(task):
    source = [] if documentation_edits(task) else [file for file, _ in targets(task)]
    return list(dict.fromkeys([*source, *task.get('edit_files', []), *task.get('test_files', [])]))


def identity(task):
    return (task['id'], task['module_id'], task['delivery_scope'], task['depends_on'],
            task.get('kind'), task.get('integration_scope'), sorted(targets(task)),
            sorted(task['test_files']) if task.get('kind') == 'integration' else None,
            task.get('review_test'),
            task.get('dispatch_requirements'),
            task.get('publication_source_task'),
            sorted(task.get('edit_files', [])))


def read_only_intent(task):
    """Recognize explicit no-edit boundaries, not merely an empty edit manifest."""
    boundaries = '\n'.join(task.get('boundaries', []))
    return bool(re.search(r'只读(?:核验|验证|补验|检查)|(?:不得|禁止)修改源(?:代码|码)|'
                          r'\b(?:read-only|verification-only)\s+(?:task|assignment|verification|check)|'
                          r'\b(?:do not|must not)\s+(?:modify|edit|change)\s+(?:the\s+)?(?:source|code|workspace)\b',
                          boundaries, re.IGNORECASE))


def validate_target(file, symbol):
    if any(not isinstance(v, str) or not v.strip() or len(v) > 2000 or '\0' in v for v in (file, symbol)):
        raise ValueError('Missing precise function assignment file or symbol')
    path = Path(file)
    if path.is_absolute() or '..' in path.parts or not path.parts or re.search(r'[*?\[\]\r\n]', file):
        raise ValueError('Function assignment file must be project-relative')
    if re.search(r'\s|[,;，；*?]', symbol):
        raise ValueError('Function assignment must name one qualified function symbol')


def validate_targets(value):
    if not isinstance(value, list) or not 2 <= len(value) <= MAX_INTEGRATION_TARGETS:
        raise ValueError(f'Integration requires 2–{MAX_INTEGRATION_TARGETS} function targets')
    files = set()
    for target in value:
        if not isinstance(target, dict) or set(target) != {'file', 'symbol'}:
            raise ValueError('Each integration target requires file and symbol')
        file, symbol = target['file'], target['symbol']
        validate_target(file, symbol)
        if file in files:
            raise ValueError('Integration targets must use distinct files')
        files.add(file)


def identifier(value):
    return isinstance(value, str) and re.fullmatch(IDENTIFIER_PATTERN, value)


class AssignmentIdentifierError(ValueError):
    """A reviewer can repair identifier syntax without changing the task."""


def validate_identifiers(value):
    for key in ['id','module_id','integration_scope']:
        if key in value and not identifier(value[key]):
            raise AssignmentIdentifierError('Invalid function assignment '+key+
                ': use 1-64 ASCII letters, digits, underscores, dots or hyphens; '
                'start with a letter or digit (for example F1). Colons and spaces are not allowed.')


def validate(value, modules=None):
    if not isinstance(value,dict) or set(value) - {
        'edit_files', 'review_test', 'publication_check_ids', 'dispatch_requirements', 'publication_source_task'} not in (
            FIELDS, FIELDS | GATE_FIELDS, INTEGRATION_TASK_FIELDS, VERIFICATION_TASK_FIELDS):
        raise ValueError('Function assignment requires id/module_id/file/symbol/objective/inputs/outputs/boundaries/verification/depends_on/delivery_scope')
    value = copy.deepcopy(value)
    review_test = value.pop('review_test', None)
    publication_checks = value.pop('publication_check_ids', [])
    publication_source = value.pop('publication_source_task', None)
    dispatch_requirements = value.pop('dispatch_requirements', None)
    validate_identifiers(value)
    for key in ['objective','inputs','outputs']:
        if not isinstance(value[key],str) or not value[key].strip() or len(value[key])>2000 or '\0' in value[key]:
            raise ValueError('Missing precise function assignment '+key)
    if set(value) - {'edit_files'} == INTEGRATION_TASK_FIELDS:
        reason = value['atomic_reason']
        if (value['kind'] != 'integration' or not identifier(value['integration_scope'])
                or not isinstance(reason, str) or not reason.strip() or len(reason) > 1500 or '\0' in reason):
            raise ValueError('Integration requires a valid scope ID and a reason the targets must change together')
        validate_targets(value['targets'])
    else:
        validate_target(value['file'], value['symbol'])
        if set(value) - {'edit_files'} == VERIFICATION_TASK_FIELDS and (
                value['kind'] != 'verification' or value['test_files']):
            raise ValueError('Verification-only tasks cannot write test files')
    edits = value.get('edit_files', [])
    if (not isinstance(edits, list) or len(edits) > 20
            or any(not isinstance(name, str) or not name or len(name) > 512 for name in edits)
            or len(set(edits)) != len(edits)):
        raise ValueError('edit_files must contain at most 20 distinct exact project-relative paths')
    if edits and (not GATE_FIELDS <= value.keys() or value.get('kind') in ('integration', 'verification')):
        raise ValueError('edit_files requires a verified implementation assignment, not integration or verification')
    for name in edits:
        validate_target(name, 'file')
        if str(Path(name)) != name or any(ord(c) < 32 for c in name) or name in ('.', ''):
            raise ValueError('edit_files must use canonical exact paths')
    for key in ['boundaries','verification','depends_on']:
        v=value[key]
        limit = MAX_PLAN_TASKS if key == 'depends_on' else 20
        if not isinstance(v,list) or len(v)>limit or any(not isinstance(s,str) or not s.strip() or len(s)>1500 for s in v):
            raise ValueError('Invalid function assignment '+key)
        if key == 'depends_on' and len(set(v)) != len(v):
            raise ValueError('Function assignment depends_on must contain distinct IDs')
    if not value['boundaries'] or not value['verification']:
        raise ValueError('Function assignment requires boundaries and behavioral verification')
    if value['delivery_scope'] not in ['function','module','requirement']:
        raise ValueError('Invalid function delivery scope')
    if modules is not None and value['module_id'] not in modules:
        raise ValueError('Function assignment names an unknown module')
    if GATE_FIELDS <= value.keys():
        for key in GATE_FIELDS:
            entries = value[key]
            if (not isinstance(entries, list) or len(entries) > GATE_LIST_LIMITS[key]
                    or any(not isinstance(x, str) or not x or len(x) > 512 for x in entries)
                    or len(set(entries)) != len(entries) or (not entries and key != 'test_files')):
                raise ValueError('Invalid function assignment ' + key)
    if (not isinstance(publication_checks, list) or len(publication_checks) > 30
            or any(not isinstance(key, str) or key not in value.get('check_ids', []) for key in publication_checks)
            or len(set(publication_checks)) != len(publication_checks)):
        raise ValueError('发布树检查须选用当前派单已批准的检查编号。')
    if publication_checks:
        value['publication_check_ids'] = publication_checks
    if publication_source is not None:
        if (not identifier(publication_source) or publication_source not in value['depends_on']
                or value.get('kind') != 'verification' or value['delivery_scope'] != 'function'
                or not publication_checks):
            raise ValueError('历史发布补验须引用一个前置派单，并选用已批准的发布树检查。')
        value['publication_source_task'] = publication_source
    if dispatch_requirements is not None:
        from auto_monitor.dispatch_preflight import validate as validate_preflight

        if not GATE_FIELDS <= value.keys() or value.get('kind') == 'verification':
            raise ValueError('派前写入条件仅用于具备正式检查的实现派单。')
        validate_preflight(dispatch_requirements, value)
        value['dispatch_requirements'] = dispatch_requirements
    if review_test is not None:
        if (not isinstance(review_test, dict) or set(review_test) != {'path', 'source'}
                or not isinstance(review_test['path'], str) or review_test['path'] not in value.get('test_files', [])
                or not isinstance(review_test['source'], str) or not review_test['source'].strip()
                or '\0' in review_test['source'] or len(review_test['source'].encode()) > 8192):
            raise ValueError('Reviewer test must provide one declared test path and 1–8192 bytes of test source')
        value['review_test'] = review_test
    if value.get('edit_files') and value.get('kind') not in ('verification', 'integration'):
        # Declared tests already have their own ownership and protection checks.
        # Listing them twice does not grant additional source-file permissions.
        value['edit_files'] = [name for name in value['edit_files'] if name not in value.get('test_files', [])]
    if len(json.dumps(value,ensure_ascii=False).encode())>16000:
        raise ValueError('Function assignment exceeds 16 KiB')
    return value


class FunctionTasks:
    def __init__(self, saved=None):
        if saved is None:
            saved={'current':None,'accepted':[]}
        if not isinstance(saved,dict) or set(saved)!={'current','accepted'} or not isinstance(saved['accepted'],list) or len(saved['accepted'])>200:
            raise ValueError('Invalid function dispatch checkpoint')
        self.current=validate(saved['current']) if saved['current'] is not None else None
        self.accepted=copy.deepcopy(saved['accepted'])
        seen=set()
        for item in self.accepted:
            if not isinstance(item,dict) or set(item) - {'file_hashes', 'protocol_approval','accepted_at','accepted_at_source'} not in (
                    {'task','round','tree','evidence'}, {'task','round','tree','evidence','verification','symbol_hash'},
                    {'task','round','tree','evidence','verification','target_hashes'},
                    {'task','round','tree','evidence','external_delivery'}):
                raise ValueError('Invalid accepted function checkpoint')
            if ('accepted_at' in item and not acceptance_time(item['accepted_at'])
                    or 'accepted_at_source' in item and (not isinstance(item['accepted_at_source'],str)
                        or item['accepted_at_source'] not in SOURCES or 'accepted_at' not in item)):
                raise ValueError('Invalid accepted function timestamp')
            if 'protocol_approval' in item:
                approval = item['protocol_approval']
                if (not isinstance(approval, dict)
                        or set(approval) != {'version', 'review_log', 'candidate_id', 'report_digest'}
                        or approval['version'] != 1 or approval['candidate_id'] != item['tree']
                        or not isinstance(approval['review_log'], str)
                        or Path(approval['review_log']).name != approval['review_log']
                        or not isinstance(approval['report_digest'], str)
                        or not re.fullmatch(r'[a-f0-9]{64}', approval['report_digest'])):
                    raise ValueError('Invalid protocol acceptance checkpoint')
            task=validate(item['task'])
            if 'external_delivery' in item:
                delivery = item['external_delivery']
                if (not isinstance(delivery, dict)
                        or set(delivery) != {'run_dir', 'workspace', 'commit', 'tree', 'checks_digest'}
                        or any(not isinstance(value, str) for value in delivery.values())
                        or not all(Path(delivery[key]).is_absolute() for key in ('workspace', 'run_dir'))
                        or not re.fullmatch(r'[0-9a-f]{40,64}', delivery['commit'])
                        or delivery['tree'] != item['tree']
                        or not re.fullmatch(r'[0-9a-f]{64}', delivery['checks_digest'])):
                    raise ValueError('Invalid external assignment acceptance')
            if (task['id'] in seen or not set(task['depends_on']) <= seen or type(item['round']) is not int or item['round']<1
                    or not isinstance(item['tree'], str) or not re.fullmatch('[0-9a-f]{64}',item['tree'])):
                raise ValueError('Invalid accepted function version')
            if not isinstance(item['evidence'],list) or any(not isinstance(e,str) for e in item['evidence']) or len(json.dumps(item).encode())>24000:
                raise ValueError('Invalid accepted function evidence')
            if 'verification' in item:
                files = item.get('file_hashes', {})
                if (not isinstance(files, dict) or set(files) != set(task.get('edit_files', []))
                        or any(h is not None and (not isinstance(h, str) or not re.fullmatch('[0-9a-f]{64}', h))
                               for h in files.values())):
                    raise ValueError('Invalid accepted assignment file verification')
                checks = item['verification']
                if task.get('kind') == 'integration':
                    hashes = item.get('target_hashes')
                    valid_hashes = (isinstance(hashes, dict) and set(hashes) == {file for file, _ in targets(task)}
                                    and all(isinstance(h, str) and re.fullmatch('[0-9a-f]{64}', h) for h in hashes.values()))
                else:
                    digest = item.get('symbol_hash')
                    valid_hashes = isinstance(digest, str) and re.fullmatch('[0-9a-f]{64}', digest)
                if (not GATE_FIELDS <= task.keys() or not isinstance(checks, dict) or set(checks) != set(task['check_ids'])
                        or not valid_hashes
                        or any(not isinstance(log, str) or not re.fullmatch(r'[0-9]+-check-[0-9]+\.log', log) for log in checks.values())):
                    raise ValueError('Invalid accepted function verification')
            elif task.get('kind') == 'integration' and not any(key in item for key in ('external_delivery', 'protocol_approval')):
                raise ValueError('Accepted integration requires verification for every target')
            seen.add(task['id'])
        if self.current and (self.current['id'] in seen or not set(self.current['depends_on']) <= seen):
            raise ValueError('Saved assignment repeats accepted work or has unaccepted dependencies')

    def export(self):return copy.deepcopy({'current':self.current,'accepted':self.accepted})


def assignment_schema():
    """Describe the assignments accepted by the current role protocol."""
    next_schema = copy.deepcopy(NEXT_SCHEMA)
    task = next_schema['anyOf'][1]
    task['properties'].update({k: {'type': 'array', 'maxItems': GATE_LIST_LIMITS[k], 'items': {'type': 'string'}} for k in GATE_FIELDS})
    task['properties']['check_ids']['description'] = 'Approved check IDs, auto:N for the Nth declared Python unittest, Node, Cargo integration or native Swift test file, or regression:N from the watcher catalog of already accepted tests. Watcher derives the local test command; do not provide shell commands.'
    task['required'].extend(sorted(GATE_FIELDS))
    task['properties']['edit_files'] = {'type': 'array', 'maxItems': 20, 'items': {'type': 'string'}, 'description': 'Exact files for one atomic change, including resources, project registration, helpers or docs. Listed source files permit whole-file edits. Use [] for strict single-function work. Never list existing tests, unneeded files or patterns. Prose boundaries grant no extra writes.'}
    task['required'].append('edit_files')
    verification = copy.deepcopy(task)
    verification['properties']['kind'] = {'type': 'string', 'enum': ['verification']}
    verification['required'].append('kind')
    next_schema['anyOf'].append(verification)
    grouped = copy.deepcopy(task)
    for key in ('file', 'symbol'):
        grouped['properties'].pop(key)
    grouped['properties'].update({'kind': {'type': 'string', 'enum': ['integration']}, 'integration_scope': copy.deepcopy(IDENTIFIER_SCHEMA), 'atomic_reason': {'type': 'string'}, 'targets': {'type': 'array', 'items': {'type': 'object', 'additionalProperties': False, 'properties': {k: {'type': 'string'} for k in ('file', 'symbol')}, 'required': ['file', 'symbol']}}})
    grouped['required'] = sorted(INTEGRATION_TASK_FIELDS | {'edit_files'})
    next_schema['anyOf'].append(grouped)
    for variant in next_schema['anyOf'][1:]:
        from auto_monitor.dispatch_preflight import SCHEMA as PREFLIGHT_SCHEMA
        variant['properties']['publication_check_ids'] = {'type': 'array', 'maxItems': 30, 'items': {'type': 'string'}, 'description': 'Selected check_ids that must run on the exact Git publication tree. Use [] for standard workspace checks.'}
        variant['required'].append('publication_check_ids')
        test_schema = {'type': 'object', 'additionalProperties': False, 'properties': {'path': {'type': 'string'}, 'source': {'type': 'string'}}, 'required': ['path', 'source']}
        verification_only = variant is verification
        if verification_only:
            variant['properties']['publication_source_task'] = {'type': ['string', 'null'], 'description': 'Direct prerequisite whose accepted business commit supplies the exact tree for publication_check_ids. Use null for current candidate checks.'}
            variant['required'].append('publication_source_task')
        variant['properties']['dispatch_requirements'] = {'type': 'null'} if verification_only else {'anyOf': [{'type': 'null'}, PREFLIGHT_SCHEMA], 'description': 'Required before any write. Use project_worktree and fixed publication check bindings when the assignment requires isolation or exact protected tests. This does not grant permissions.'}
        variant['required'].append('dispatch_requirements')
        variant['properties']['review_test'] = {'type': 'null'} if verification_only else {'anyOf': [{'type': 'null'}, test_schema], 'description': 'Reviewer-authored test that invokes the assigned behavior. Path must be in test_files.'}
        variant['required'].append('review_test')
    return next_schema
