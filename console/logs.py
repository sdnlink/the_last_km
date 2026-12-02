"""Page retained log files with a sparse newline index and bounded responses."""

from array import array
from collections import OrderedDict
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import threading

from auto_monitor.redaction import redactor
from auto_monitor.run_storage import open_log
from auto_monitor.history import PROTOCOL_ROLE

PUBLIC_LOG_NAME = re.compile(
    r'console\.log|monitor\.log|events(?:\.previous)?\.jsonl|referee(?:-archive|-browser)?-decisions\.json'
    r'|field-check-archive-[a-f0-9]{64}\.json'
    r'|saved-tree-check-[a-f0-9]{64}\.(?:json|log)'
    r'|verification-recovery\.json'
    r'|requirements-workspace-change\.json|assignment-preflight\.log'
    r'|\d+-(?:(?:worker|referee|reviewer(?:-repair-\d+|-preflight|-publication-repair-\d+)?)(?:-text)?\.(?:log|md)'
    r'|check-\d+(?:-attempt-\d+)?\.log)'
    rf'|\d+-{PROTOCOL_ROLE}(?:-text\.md|\.log)'
)

_ISO_TIME = re.compile(r'^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})(?=\s|\]|$)')


def line_time(text: str) -> str | None:
    value = text.lstrip()
    if value.startswith('{'):
        try:
            entry = json.loads(value)
            value = entry.get('at') or entry.get('timestamp')
        except ValueError:
            return None
    if not isinstance(value, str):
        return None
    match = _ISO_TIME.match(value.removeprefix('['))
    if match:
        try:
            return datetime.fromisoformat(match[0]).isoformat()
        except ValueError:
            pass
    return None


class LogReader:
    stride = 128
    limit_bytes = 65536

    def __init__(self):
        self._lock = threading.Lock()
        self.indexes = OrderedDict()

    def forget(self, run: Path) -> None:
        with self._lock:
            for path in list(self.indexes):
                if Path(path).parent == run:
                    self.indexes.pop(path, None)

    def read(self, path: Path | None, page: int, page_size: int) -> dict:
        if path is None:
            return self._empty(page_size)
        with open_log(path) as (stream, stat, archived):
            identity = (stat.st_dev, stat.st_ino)
            with self._lock:
                previous = self.indexes.pop(str(path), None)
            if (previous and previous['identity'] == identity and stat.st_size >= previous['physical_size']
                    and (not archived and stat.st_size > previous['physical_size']
                         or stat.st_size == previous['physical_size'] and stat.st_mtime_ns == previous['mtime'])):
                index = previous
            else:
                index = {'identity': identity, 'size': 0, 'breaks': 0,
                         'anchors': array('Q', [0]), 'newline': False}
            offset = index['size']
            scan = not archived or not index.get('complete')
            if scan:
                stream.seek(offset)
            while scan and (archived or offset < stat.st_size):
                block = stream.read(65536 if archived else min(65536, stat.st_size - offset))
                if not block:
                    break
                pos = 0
                while True:
                    found = block.find(b'\n', pos)
                    if found == -1:
                        break
                    index['breaks'] += 1
                    if index['breaks'] % self.stride == 0:
                        index['anchors'].append(offset + found + 1)
                    pos = found + 1
                index['newline'] = block.endswith(b'\n')
                offset += len(block)
            index.update(size=offset, physical_size=stat.st_size, mtime=stat.st_mtime_ns, complete=archived)
            with self._lock:
                self.indexes[str(path)] = index
                while len(self.indexes) > 8:
                    self.indexes.popitem(last=False)
            total = index['breaks'] + int(bool(offset) and not index['newline'])
            pages = max(1, (total + page_size - 1) // page_size)
            page = pages if page == 0 else max(1, min(page, pages))
            start = (page - 1) * page_size
            anchor = start // self.stride
            stream.seek(index['anchors'][min(anchor, len(index['anchors']) - 1)])
            for _ in range(start - anchor * self.stride):
                self._line(stream, 0, offset)
            lines = []
            # A single enormous line must not crowd out all other requested lines.
            line_limit = max(128, self.limit_bytes // page_size - 112)
            redact_line = redactor()
            for number in range(start, min(total, start + page_size)):
                raw, truncated = self._line(stream, line_limit, offset)
                text = redact_line(raw.decode('utf-8', errors='replace').rstrip('\r\n'))
                at = line_time(text)
                text = text.encode('utf-8')[:line_limit].decode('utf-8', errors='ignore')
                if truncated:
                    text += ' …（本行过长，已截断）'
                lines.append({'number': number + 1, 'text': text, 'truncated': truncated, 'at': at})
            content = '\n'.join(line['text'] for line in lines)
            if lines and raw.endswith(b'\n'):
                content += '\n'
            return {'content': content, 'lines': lines,
                    'file_updated_at': datetime.fromtimestamp(stat.st_mtime, timezone.utc).isoformat(),
                    'page': page, 'page_size': page_size, 'pages': pages, 'total_lines': total,
                    'start_line': start + 1 if total else 0, 'end_line': min(total, start + page_size),
                    'limit_bytes': self.limit_bytes}

    @staticmethod
    def _line(stream, limit: int, end: int) -> tuple[bytes, bool]:
        raw = stream.readline(min(limit + 1, max(0, end - stream.tell())))
        truncated = len(raw) > limit
        while raw and not raw.endswith(b'\n') and stream.tell() < end:
            block = stream.readline(min(65536, end - stream.tell()))
            if not block or block.endswith(b'\n'):
                break
        return raw[:limit], truncated

    def _empty(self, page_size: int) -> dict:
        return {'content': '', 'lines': [], 'file_updated_at': None, 'page': 1, 'page_size': page_size, 'pages': 1,
                'total_lines': 0, 'start_line': 0, 'end_line': 0, 'limit_bytes': self.limit_bytes}
