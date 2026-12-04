"""Bind pre-review check receipts to one immutable submitted candidate."""
import copy
import hashlib
import json
import os
import re
import shutil
from pathlib import Path
from auto_monitor.redaction import redact
from auto_monitor.run_storage import open_log
from auto_monitor.storage import write_json

MAX_CHECK_LOG_BYTES = 32 * 1024 * 1024


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(',', ':')).encode()).hexdigest()


def publication_commands(context):
    return {row['original']: row['command'] for row in context.get('publication_checks', [])}


def covers_configured_checks(context, checks):
    commands = context.get('commands')
    bindings = context.get('publication_checks', [])
    if not isinstance(commands, list) or not isinstance(bindings, list):
        return False
    if bindings:
        tree = context.get('publication_tree')
        ids = (context.get('task') or {}).get('publication_check_ids', [])
        if 'rebased_publication_check_ids' in context:
            rebound = context['rebased_publication_check_ids']
            if (not isinstance(rebound, list) or rebound[:len(ids)] != ids
                    or any(not isinstance(value, str) or
                           not (re.fullmatch(r'auto:[1-9][0-9]*', value) or
                                context.get('resolution_digest') and value in (context.get('task') or {}).get('check_ids', []))
                           for value in rebound[len(ids):])):
                return False
            ids = rebound
        if (not isinstance(tree, str) or not re.fullmatch(r'[0-9a-f]{40}|[0-9a-f]{64}', tree)
                or context.get('configured_checks') != list(checks)
                or any(not isinstance(row, dict) or row.get('git_tree') != tree
                       or not isinstance(row.get('check_id'), str)
                       or not isinstance(row.get('original'), str)
                       or not isinstance(row.get('command'), str) or row['command'] not in commands
                       for row in bindings)
                or [row.get('check_id') for row in bindings] != ids):
            return False
        configured = {f'check:{index}': command for index, command in enumerate(checks, 1)}
        if any(row['check_id'].startswith('check:') and configured.get(row['check_id']) != row['original']
               for row in bindings):
            return False
    replacements = publication_commands(context)
    return all(replacements.get(command, command) in commands for command in checks)


def observed_assertion_failure(receipt, run):
    """Use actual failed-test output, never infer a product bug from exit 1 alone."""
    return any(output for _, output in _failed_assertion_outputs(receipt, run))


def assertion_signature(receipt, run, command):
    for executed, output in _failed_assertion_outputs(receipt, run):
        if executed == command and output:
            stable = re.sub(r'(?m)^\s*duration_ms: .*\n|^Ran (\d+) tests? in [\d.]+s$', r'\1', output)
            return hashlib.sha256(stable.encode()).hexdigest()
    return None


def failed_assertion_locations(receipt, run, root, paths):
    """Find corroborating test locations in every failed check's saved output."""
    locations = []
    for command, output in _failed_assertion_outputs(receipt, run):
        found = []
        for path in paths:
            names = '|'.join(re.escape(str(name)) for name in (root / path, path))
            for match in re.finditer(r'(?<![\w./-])(?:' + names + r')(?::|", line )(\d{1,9})\b', output):
                found.append((path, int(match[1])))
        if not found:
            return []
        locations.append((command, sorted(set(found))))
    return locations


def _failed_assertion_outputs(receipt, run):
    for item in receipt.get('checks', []):
        if item.get('status') != 'check_failed':
            continue
        path = Path(run)/item['log']
        output = ''
        try:
            # Callers validate receipt/log hashes first. Skip command text:
            # mentioning an assertion in the requested command is not evidence.
            with open_log(path) as (stream, _, _):
                stream.readline()
                stream.readline()
                output = stream.read(MAX_CHECK_LOG_BYTES).decode('utf-8', errors='replace')
        except (OSError, EOFError):
            pass
        asserted = re.search(r'AssertionError|FAILED \((?:failures|errors)=|'
                             r'(?m:^not ok [0-9]+)|test result: FAILED|panicked at|XCTAssert.*failed', output)
        yield item['command'], output if asserted else ''


def log_hashes(run, results):
    hashes = {}
    for item in results:
        if not isinstance(item,dict):
            return None
        name = item.get('log', '')
        if not isinstance(name, str) or not re.fullmatch(r'[0-9]+-check-[0-9]+(?:-attempt-[0-9]+)?\.log', name):
            return None
        path = Path(run)/name
        try:
            with open_log(path) as (stream, _, _):
                size = 0
                digest = hashlib.sha256()
                while chunk := stream.read(64 * 1024):
                    size += len(chunk)
                    if size > MAX_CHECK_LOG_BYTES:
                        return None
                    digest.update(chunk)
                hashes[name] = digest.hexdigest()
        except (OSError, EOFError):
            return None
    return hashes


def verified_log(path, expected_digest):
    with open_log(path) as (stream, _, _):
        content = stream.read(MAX_CHECK_LOG_BYTES + 1)
    if len(content) > MAX_CHECK_LOG_BYTES or hashlib.sha256(content).hexdigest() != expected_digest:
        raise ValueError('检查日志已变化或超过回执大小限制。')
    return content


def intact(receipt):
    return (isinstance(receipt, dict) and receipt.get('version') == 1
            and receipt.get('digest') == digest({key: value for key, value in receipt.items() if key != 'digest'}))


def retained_results(receipt, run, context):
    """Reuse only individually passing checks with identical declared inputs.

    ``check_fingerprints`` is keyed by the exact command and must cover the
    check's source files, environment, toolchain, configuration and dependency
    inputs. Round and candidate tree are deliberately outside that fingerprint:
    a new candidate may leave a particular check unaffected. Legacy receipts
    without per-check fingerprints remain reusable only for an identical context.
    """
    if (not intact(receipt) or not isinstance(receipt.get('checks'), list)
            or not isinstance(receipt.get('logs'), dict)
            or not isinstance(context, dict) or not isinstance(context.get('commands'), list)):
        return {}
    previous = receipt.get('context')
    if not isinstance(previous, dict) or not isinstance(previous.get('commands'), list):
        return {}
    if log_hashes(run, receipt['checks']) != receipt.get('logs'):
        return {}
    old_fingerprints = previous.get('check_fingerprints')
    new_fingerprints = context.get('check_fingerprints')
    if not isinstance(old_fingerprints, dict) or not isinstance(new_fingerprints, dict):
        if previous != context:
            return {}
    old_results = {command: result for command, result in zip(previous['commands'], receipt['checks'])
                   if isinstance(result, dict)}
    reusable = {}
    for command in context['commands']:
        result = old_results.get(command)
        if not isinstance(result, dict) or result.get('status') != 'passed' or result.get('command') != redact(command):
            continue
        if isinstance(old_fingerprints, dict) and isinstance(new_fingerprints, dict):
            if command not in old_fingerprints or old_fingerprints.get(command) != new_fingerprints.get(command):
                continue
        elif previous != context:
            continue
        reusable[command] = result
    return reusable


def create(run, context, snapshot, passed):
    results = snapshot.get('checks', [])
    receipt = {'version': 1, 'context': context, 'checks': results,
               'passed': bool(passed), 'source_changed': bool(snapshot.get('source_changed')),
               'complete': len(results) == len(context['commands']),
               'logs': log_hashes(run, results),
               'passed_commands': {command:item['log'] for command,item in zip(context['commands'],results)
                                   if item['status']=='passed'}}
    receipt['digest'] = digest(receipt)
    return receipt


def review_summary(receipt, manifest=None):
    """Present check results once, with log references for the full evidence."""
    context = receipt['context']
    summary = {key: receipt[key] for key in ('passed', 'complete', 'source_changed', 'digest')}
    summary.update(round=context['round'], tree=context['tree'], expected_checks=len(context['commands']))
    if context.get('task'):
        summary['task_id'] = context['task']['id']
    if context.get('publication_tree'):
        summary['publication_tree'] = context['publication_tree']
    if context.get('publication_source'):
        summary['publication_source'] = context['publication_source']
    if receipt.get('reused_from'):
        summary['reused_from'] = receipt['reused_from']
    if receipt.get('scope_gaps'):
        summary['scope_gaps'] = receipt['scope_gaps']
    summary['checks'] = [
        {key: check[key] for key in ('status', 'exit_code', 'log', 'reused_from') if key in check}
        for check in receipt['checks']
    ]
    bindings = {item['command']: {key: item[key] for key in ('check_id', 'git_tree', 'base')}
                for item in context.get('supplemental_checks', []) if 'git_tree' in item}
    executed = set()
    for position, (check, result) in enumerate(zip(receipt['checks'], summary['checks'])):
        command = check['command']
        if position < len(context['commands']) and redact(context['commands'][position]) == command:
            command = context['commands'][position]
        executed.add(command)
        if manifest is not None:
            result.update(manifest.get(command, {}))
        if command in bindings:
            result.update(bindings[command])
    if manifest is not None:
        summary['not_run'] = [manifest[command] for command in context['commands'] if command not in executed]
    return summary


def valid(receipt, run, context):
    if (not isinstance(receipt,dict) or receipt.get('version') != 1 or receipt.get('context') != context
            or not isinstance(context,dict) or not isinstance(receipt.get('checks'),list)
            or not isinstance(context.get('commands'),list)
            or not isinstance(receipt.get('passed_commands'),dict)
            or any(type(receipt.get(key)) is not bool for key in ['passed','complete','source_changed'])):
        return False
    if receipt['passed'] and (not receipt['complete'] or receipt['source_changed']
            or len(receipt['checks']) != len(context['commands'])
            or any(not isinstance(item,dict) or item.get('status') != 'passed' for item in receipt['checks'])
            or set(receipt['passed_commands']) != set(context['commands'])):
        return False
    return (intact(receipt) and receipt.get('logs') is not None
            and log_hashes(run, receipt['checks']) == receipt['logs'])


def archive(run, receipt):
    """Keep the preceding attempt and its logs before rechecking the same round."""
    if not isinstance(receipt,dict) or not valid(receipt, run, receipt.get('context')):
        return None
    run = Path(run)
    index = receipt['context']['round']
    attempt = 1
    while ((run/f'{index:03d}-checks-attempt-{attempt:03d}.json').exists()
           or any((run/(Path(item['log']).stem+f'-attempt-{attempt:03d}.log')).exists()
                  for item in receipt['checks'])):
        attempt += 1
    saved = copy.deepcopy(receipt)
    names = {}
    for item in saved['checks']:
        source = run/item['log']
        name = source.stem+f'-attempt-{attempt:03d}.log'
        with open_log(source) as (original, _, _), (run/name).open('xb') as stream:
            shutil.copyfileobj(original, stream)
            stream.flush()
            os.fsync(stream.fileno())
        names[item['log']] = name
        item['log'] = name
    saved['passed_commands'] = {command:names[name] for command,name in saved['passed_commands'].items()}
    saved['failures'] = list(saved.get('failures',[]))
    for old,new in names.items():
        saved['failures'] = [text.replace(old,new) for text in saved['failures']]
    saved['logs'] = log_hashes(run, saved['checks'])
    saved['digest'] = digest({key:value for key,value in saved.items() if key!='digest'})
    name = f'{index:03d}-checks-attempt-{attempt:03d}.json'
    write_json(run/name, saved, durable=True)
    return name
