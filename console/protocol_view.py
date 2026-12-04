"""Present role execution reports and expose only their declared local artifacts."""
import os
from pathlib import Path
import stat

from auto_monitor.directions import Directions
from auto_monitor.worker_artifacts import readable_directory, directory as artifact_directory


def presentation(run, state):
    if state.get('pipeline_mode') != 'protocol':
        return {}
    value = Directions(run).read('protocol-pipeline.json', 16*1024*1024)
    result = {key: value.get(key) for key in ('phase', 'round', 'candidate_id', 'execution_root', 'requests',
                                          'worker_report_round', 'worker_report_root',
                                          'worker_report_at', 'reviewer_report_at', 'referee_report_at', 'terminal_status',
                                          'worker_report', 'reviewer_report', 'referee_report', 'wait_condition',
                                          'review_arbitration')}
    result['review_guard'] = [{key: row.get(key) for key in
        ('task_id', 'stage', 'total', 'since_arbitration', 'identical', 'same_candidate', 'arbitrations',
         'issue_key', 'issue_no_progress', 'limits')}
        for row in value.get('review_guard', {}).get('entries', {}).values()]
    result['execution_base'] = str(readable_directory(state.get('cwd'), run))
    if state.get('cwd'):
        result['execution_base'] = str(artifact_directory(state['cwd'], run))
    merge=value.get('main_merge') or {}
    result['main_merge']={key:merge.get(key) for key in ('status','source_commit','target_ref','target_before','commit','tree','error','at','merged_at','worker_at','reviewer_at')}
    return result


def read_artifact(run, state, name):
    """Use a recorded Worker root and no-follow opens; never accept arbitrary paths."""
    if state.get('pipeline_mode') != 'protocol' or not isinstance(name, str):
        raise ValueError('该任务没有协议流水线 Worker 产物。')
    legacy = run.resolve() / 'worker-execution'
    root = readable_directory(state.get('cwd'), run)
    original = artifact_directory(state['cwd'], run) if state.get('cwd') else root
    bases = (root, legacy, original)
    name = Path(name).as_posix()
    allowed = set()
    records = list(state.get('rounds', []))
    parts = Path(name).parts
    if parts and parts[0].startswith('main-merge-'):
        for manifest_path in run.glob('*-main-merge.json'):
            manifest=Directions(run).read(manifest_path.name,16*1024*1024)
            for evidence in (manifest, manifest.get('previous_verification') or {}):
                base=Path(evidence.get('execution_root',''))
                if any(base.is_relative_to(parent) for parent in bases) and '..' not in base.parts:
                    records.append({'role':'worker','index':0,'artifact_base':str(base),
                        'watcher_result':{'protocol':evidence.get('worker_report') or {}}})
    if parts and parts[0].isascii() and parts[0].isdecimal() and 0 < len(parts[0]) <= 10:
        index = int(parts[0])
        manifest = Directions(run).read(f'{index:03d}-worker-execution.json', 2*1024*1024)
        if manifest.get('round') == index and isinstance(manifest.get('report'), dict):
            records.append({'role':'worker', 'index':index,
                            'watcher_result':{'protocol':manifest['report']}})
    for record in records:
        if record.get('role') != 'worker':
            continue
        metadata = record.get('watcher_result', {})
        report = metadata.get('protocol', {})
        for result in report.get('execution_results', []):
            for path in [result['stdout'], result['stderr'], *result['artifacts']]:
                if not path:
                    continue
                candidate = Path(path)
                if not candidate.is_absolute():
                    candidate = Path(record['artifact_base']) / candidate if record.get('artifact_base') else root / str(record['index']) / candidate
                relative = None
                for base in bases:
                    try:
                        relative = candidate.relative_to(base)
                        break
                    except ValueError:
                        pass
                if relative is None:
                    continue
                if '..' not in relative.parts and relative.parts:
                    allowed.add(str(relative))
    if name not in allowed:
        raise ValueError('产物未出现在 Worker 执行报告中。')
    directory = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        for part in parts[:-1]:
            child = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=directory)
            os.close(directory)
            directory = child
        descriptor = os.open(parts[-1], os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
        with os.fdopen(descriptor, 'rb') as handle:
            info = os.fstat(handle.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_size > 16*1024*1024:
                raise ValueError('仅支持读取不超过 16 MiB 的普通产物文件。')
            data = handle.read(16*1024*1024+1)
            if len(data) > 16*1024*1024:
                raise ValueError('产物读取期间超过 16 MiB，请直接检查本地文件。')
            return data
    finally:
        os.close(directory)
