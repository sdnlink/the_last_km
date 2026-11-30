"""Bounded transport waits and durable end-of-budget handoffs."""
import json
import re
import time


def transient_model_failure(interruption, error):
    """Recognize provider transport failures, including a CLI's final failed reconnect."""
    if interruption:
        return interruption == 'network retry budget'
    if re.search(r'\b(?:401|403)\b|unauthorized|invalid.api.key|authentication', error, re.I):
        return False
    return bool(re.search(
        r'stream disconnected before completion|idle timeout waiting for SSE|upstream request failed|'
        r'\b429 Too Many Requests\b|(?:unexpected |http )status(?: code)?[ :]+429\b|'
        r'\b(?:502 Bad Gateway|503 Service Unavailable|504 Gateway Timeout)\b|'
        r'(?:unexpected |http )status(?: code)?[ :]+50[234]\b|'
        r'connection (?:reset|refused|closed)|error sending request for url',
        error, re.I,
    ))


class RetryWatch:
    def __init__(self, limit_s):
        self.limit_s = limit_s
        self.since = None
        self.buffers = ['', '']

    def feed(self, stream, chunk):
        self.buffers[stream] += chunk.decode('utf-8', errors='replace')
        lines = self.buffers[stream].split('\n')
        self.buffers[stream] = lines.pop()[-8192:]
        for line in lines:
            value = None
            try:
                value = json.loads(line)
            except ValueError:
                pass
            kind = value.get('type', '') if isinstance(value, dict) else ''
            if not isinstance(kind, str):
                continue
            error_item = isinstance(value, dict) and isinstance(value.get('item'), dict) and value['item'].get('type') == 'error'
            retry = bool(re.match(r'^\s*(?:Reconnecting|Retrying|Retry attempt|stream error)', line, re.I)
                         or (kind == 'error' or error_item) and re.search(r'connection|upstream|50[234]|retry|reconnecting', line, re.I))
            if retry:
                if self.since is None:
                    self.since = time.monotonic()
            elif stream == 0 and line.strip() and not error_item and kind not in {'turn.started', 'thread.started', 'error'}:
                self.since = None

    def exhausted(self):
        return bool(self.limit_s and self.since is not None and time.monotonic()-self.since >= self.limit_s)


def reserve_seconds(max_runtime):
    return min(120, max_runtime * .05) if max_runtime >= 300 else 0
