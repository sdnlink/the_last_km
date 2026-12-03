"""Select only attachments belonging to the current requirement and amendments."""
from pathlib import Path

from auto_monitor.directions import Directions


def active(host):
    initial = Directions(host.run_dir).read('requirement-attachments.json').get('attachments', [])
    queued = (host.active_queued_requirement or {}).get('attachments', [])
    records = [*initial, *queued]
    for message in host.directions.messages():
        records.extend(message.get('attachments', []))
    unique = {}
    root = Path(host.run_dir).resolve() / 'requirement-files'
    for item in records:
        # All paths must refer to the run's immutable, retained input files.
        if not isinstance(item, dict) or not isinstance(item.get('id'), str):
            raise ValueError('需求附件记录无效。')
        for key in ('path', 'text_path'):
            path = Path(item[key])
            if not path.resolve().is_relative_to(root) or not path.is_file() or path.is_symlink():
                raise ValueError('需求附件缺失或路径无效：' + str(path))
        for name in item.get('image_paths', []):
            path = Path(name)
            if not path.resolve().is_relative_to(root) or not path.is_file() or path.is_symlink():
                raise ValueError('需求图片缺失或路径无效：' + str(path))
        unique[item['id']] = item
    return list(unique.values())
