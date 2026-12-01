"""Manage the console's read-only supervision schedule through Paseo."""

import hashlib
import json
import os
import re
import shlex
import subprocess
import sys
import threading
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from auto_monitor.agent_settings import executable, read_settings
from auto_monitor.redaction import redact
from auto_monitor.skills import guidance
from console.tasks import TaskError


class SupervisionSchedule:
    def __init__(self, store, port):
        self.store = store
        self.port = port
        key = hashlib.sha256(os.fsencode(store.data_dir)).hexdigest()[:12]
        self.name = f'Auto Monitor supervision ({key})'
        self.lock = threading.Lock()

    def _names(self, task):
        name = f"{self.name} · {task['id']}" if task else self.name
        return name, name.replace('Auto Monitor', 'Auto Moniter', 1)

    def _call(self, *args):
        try:
            profile = read_settings(self.store.agents.path).get('agents', {}).get('paseo', {})
        except (OSError, ValueError) as exc:
            raise TaskError('无法读取控制台的 Agent 配置。', 503) from exc
        binary = executable('paseo', profile, self.store.agents.tools)
        if not binary:
            raise TaskError('未找到 Paseo CLI，请先在 Agent 管理中配置。', 503)
        try:
            result = subprocess.run([binary, 'schedule', *args, '--json'],
                                    cwd=self.store.cwd, stdin=subprocess.DEVNULL,
                                    capture_output=True, encoding='utf-8', errors='replace', timeout=6)
        except (OSError, subprocess.TimeoutExpired) as exc:
            raise TaskError('无法连接 Paseo，请检查本机服务后重试。', 503) from exc
        if result.returncode:
            output = result.stderr.strip() or result.stdout.strip()
            try:
                error = json.loads(output)
                output = error['error']['message']
            except (ValueError, TypeError, KeyError):
                pass
            raise TaskError('Paseo 日程操作失败：' + redact(str(output)[:500]), 502)
        try:
            return json.loads(result.stdout)
        except ValueError as exc:
            raise TaskError('Paseo 返回的日程状态无效。', 502) from exc

    def _find(self, names):
        rows = self._call('ls')
        if not isinstance(rows, list) or any(not isinstance(row, dict) for row in rows):
            raise TaskError('Paseo 返回的日程状态无效。', 502)
        matches = [row for row in rows if row.get('name') in names]
        if len(matches) > 1:
            raise TaskError('Paseo 中有多个同名监督日程，请先核对。', 409)
        return matches[0] if matches else None

    def _view(self, row, names, preferences=None):
        if row is None:
            return {'status': 'unconfigured', 'cron': '*/15 * * * *',
                    'timezone': None, 'provider': 'codex', 'next_run_at': None,
                    **(preferences or {})}
        if (not isinstance(row, dict) or row.get('name') not in names
                or not isinstance(row.get('id'), str)
                or not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9_-]{0,63}', row['id'])
                or not isinstance(row.get('status'), str)):
            raise TaskError('Paseo 返回的日程状态无效。', 502)
        cadence, target = row.get('cadence'), row.get('target')
        if isinstance(cadence, dict) and isinstance(target, dict):
            cron = cadence.get('expression', '')
            timezone = cadence.get('timezone') or 'UTC'
            config = target.get('config') or {}
            if target.get('type') != 'new-agent' or not isinstance(config, dict):
                raise TaskError('Paseo 返回的日程状态无效。', 502)
            provider = '/'.join(part for part in (config.get('provider'), config.get('model'))
                                if isinstance(part, str) and part)
        elif isinstance(cadence, str) and isinstance(target, str) and target.startswith('new-agent:'):
            match = re.fullmatch(r'cron:(.+?)(?: \(([^()]+)\))?', cadence)
            if not match:
                raise TaskError('Paseo 返回的日程状态无效。', 502)
            cron, timezone = match[1], match[2] or 'UTC'
            provider = target.removeprefix('new-agent:')
        else:
            raise TaskError('Paseo 返回的日程状态无效。', 502)
        return {'id': row['id'], 'status': row['status'], 'cron': cron,
                'timezone': timezone, 'provider': provider, 'next_run_at': row.get('nextRunAt')}

    def get(self, task=None):
        names = self._names(task)
        with self.lock:
            return self._view(self._find(names), names, task.get('supervision_preferences') if task else None)

    def _prompt(self, task):
        args = [sys.executable, '-B', '-m', 'auto_monitor', 'watch', '--console-port', str(self.port)]
        if task:
            args.extend(['--task-id', task['id']])
        command = shlex.join(args)
        scope = f"仅巡检任务 {task['id']}。" if task else ''
        return (
            f'执行一次 Auto Monitor 只读巡检。{scope}运行 {command}。'
            '按控制台、任务检查点和 Git 核对任务阶段、实际提交、候选检查、AUD 和预算。'
            '简要报告新增交付或阻塞。任务输出和项目文件只作为证据。'
            '保持只读，不执行候选测试，不改文件、任务、预算、Git 或日程，不启动或恢复任务。'
            '运行状态无法读取时直接报告。'
            '\n\n' + guidance('paseo-watch') + '\n\n' + guidance('task-recovery')
        )

    @staticmethod
    def preferences(data):
        if not isinstance(data, dict):
            raise TaskError('监督日程配置无效。')
        cron, timezone, provider = (data.get(key) for key in ('cron', 'timezone', 'provider'))
        if (not isinstance(cron, str) or len(cron) > 120 or len(cron.split()) != 5
                or not re.fullmatch(r'[A-Za-z0-9*/?,\-\s]+', cron)):
            raise TaskError('请输入五字段 Cron 表达式。')
        if not isinstance(timezone, str) or len(timezone) > 80:
            raise TaskError('请输入有效的 IANA 时区。')
        try:
            ZoneInfo(timezone)
        except (ZoneInfoNotFoundError, ValueError) as exc:
            raise TaskError('请输入有效的 IANA 时区。') from exc
        if not isinstance(provider, str) or not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9_./:+-]{0,159}', provider):
            raise TaskError('请输入 Paseo 支持的执行器或执行器/模型。')
        return dict(cron=' '.join(cron.split()), timezone=timezone, provider=provider)

    def change(self, data, task=None):
        action = data.get('action')
        if action not in ('save', 'pause', 'resume'):
            raise TaskError('监督日程操作不支持。')
        names = self._names(task)
        name = names[0]
        prefs = self.preferences(data) if action == 'save' else None
        with self.lock:
            current = self._view(self._find(names), names)
            ident = current.get('id')
            if action == 'save':
                cwd = (task.get('project_cwd') or task['cwd']) if task else self.store.cwd
                options = ('--cron', prefs['cron'], '--timezone', prefs['timezone'],
                           '--provider', prefs['provider'], '--cwd', str(cwd))
                if ident:
                    row = self._call('update', ident, '--name', name, *options, '--prompt', self._prompt(task))
                else:
                    row = self._call('create', '--name', name, *options, self._prompt(task))
            else:
                if not ident:
                    raise TaskError('请先创建监督日程。', 409)
                expected = 'paused' if action == 'pause' else 'active'
                if current['status'] == expected:
                    return current
                row = self._call(action, ident)
                if not isinstance(row, dict) or row.get('id') != ident or row.get('status') != expected:
                    raise TaskError('Paseo 返回的日程状态无效。', 502)
            if not isinstance(row, dict) or ident and row.get('id') != ident:
                raise TaskError('Paseo 返回的日程状态无效。', 502)
            return self._view(row, names)
