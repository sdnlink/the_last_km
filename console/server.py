"""Serve the local console and its JSON API on loopback."""

from __future__ import annotations

import argparse
import json
import os
import secrets
import signal
import sys
import threading
import time
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from auto_monitor.paths import console_data_dir
from auto_monitor.redaction import redact
from auto_monitor.processes import process_identity
from auto_monitor.storage import write_json
from console.tasks import TaskError, TaskStore
from console.pages import page_route, render_page, asset
from console.localization import select_language, translate_html, localize_response
from console.supervision import SupervisionSchedule


STATIC = Path(__file__).with_name('static')


class ConsoleServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address, store: TaskStore):
        self.store = store
        self.csrf = secrets.token_urlsafe(32)
        super().__init__(address, Handler)
        self.supervision = SupervisionSchedule(store, self.server_address[1])
        self._next_recovery_scan = None

    def service_actions(self):
        if self._next_recovery_scan is not None and time.monotonic() >= self._next_recovery_scan:
            self._next_recovery_scan = time.monotonic() + 30
            self.store.recover_tasks()

    def scan_recovery_soon(self):
        if self._next_recovery_scan is not None:
            self._next_recovery_scan = min(self._next_recovery_scan, time.monotonic() + 1)


class Handler(BaseHTTPRequestHandler):
    server: ConsoleServer
    server_version = 'AutoMonitorConsole/1.0'

    def _send(self, status: int, body: bytes, content_type='application/json; charset=utf-8'):
        self.send_response(status)
        self.send_header('Content-Type', content_type)
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'no-store')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('X-Frame-Options', 'DENY')
        self.send_header('Content-Security-Policy', "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")
        self.end_headers()
        self.wfile.write(body)

    def _json(self, value, status=200):
        value=localize_response(value,self._language(),urlsplit(self.path).path)
        self._send(status, json.dumps(value, ensure_ascii=False, allow_nan=False).encode('utf-8'))

    def _language(self):
        return select_language(self.headers.get('Cookie',''),self.headers.get('Accept-Language',''))

    def _check_host(self):
        port = self.server.server_address[1]
        allowed = {f'127.0.0.1:{port}', f'localhost:{port}'}
        if self.headers.get('Host') not in allowed:
            raise TaskError('仅允许通过本机地址访问控制台', 403)
        origin = self.headers.get('Origin')
        if origin and origin not in {f'http://{host}' for host in allowed}:
            raise TaskError('请求来源不匹配', 403)

    def do_GET(self):
        try:
            self._check_host()
            url = urlsplit(self.path)
            route = page_route(url.path)
            static = asset(url.path) if route is None else None
            if route:
                self._send(200, render_page(*route, self.server.store.cwd,
                           needs_setup=url.path=='/' and not self.server.store.agents.initialized(), language=self._language()), 'text/html; charset=utf-8')
            elif static:
                body=static[0].read_bytes()
                if static[1].startswith('text/html'):
                    body=translate_html(body.decode('utf-8'),self._language()).encode('utf-8')
                self._send(200, body, static[1])
            elif url.path == '/api/config':
                self._json({**self.server.store.config(), 'csrf_token': self.server.csrf})
            elif url.path == '/api/agents/setup':
                self._json(self.server.store.agents.snapshot())
            elif url.path == '/api/supervision':
                self._json(self.server.supervision.get())
            elif url.path == '/api/overview':
                self._json(self.server.store.dashboard())
            elif url.path == '/api/tasks':
                self._json(self.server.store.task_summaries())
            elif url.path == '/api/resources':
                self._json(self.server.store.resource_overview())
            elif url.path.startswith('/api/tasks/'):
                parts = url.path.strip('/').split('/')
                if len(parts) == 4 and parts[3] == 'logs':
                    query = parse_qs(url.query)
                    name = query.get('file', [''])[0]
                    if query.get('full') == ['1']:
                        self._send(200, self.server.store.log_text(parts[2], name).encode('utf-8'), 'text/plain; charset=utf-8')
                    else:
                        page, size = int(query.get('page', ['1'])[0]), int(query.get('page_size', ['10'])[0])
                        self._json(self.server.store.logs(parts[2], name, page, size))
                elif len(parts) == 4 and parts[3] == 'progress':
                    self._json(self.server.store.progress(parts[2]))
                elif len(parts) == 4 and parts[3] == 'worker-artifact':
                    name = parse_qs(url.query).get('path', [''])[0]
                    self._send(200, self.server.store.worker_artifact(parts[2], name), 'text/plain; charset=utf-8')
                elif len(parts) == 4 and parts[3] == 'local-preview':
                    self._json(self.server.store.local_preview(parts[2]))
                elif len(parts) == 4 and parts[3] == 'requirement-queue':
                    self._json(self.server.store.queued_requirements(parts[2]))
                elif len(parts) == 4 and parts[3] == 'attachment':
                    from console.attachments import Attachments
                    task = self.server.store.detail(parts[2])
                    ident = parse_qs(url.query).get('id', [''])[0]
                    folder, record = Attachments(self.server.store.data_dir).selected([ident], Path(task['run_dir']))[0]
                    if not folder.is_relative_to(Path(task['run_dir']) / 'requirement-files'):
                        raise TaskError('该附件不属于当前任务', 404)
                    self._send(200, (folder / record['original']).read_bytes(), 'application/octet-stream')
                elif len(parts) == 4 and parts[3] == 'dispatch-plan':
                    query = parse_qs(url.query)
                    self._json(self.server.store.dispatch_plan(parts[2], int(query.get('page', ['1'])[0]),
                        int(query.get('page_size', ['10'])[0]), query.get('status', ['all'])[0]))
                elif len(parts) == 4 and parts[3] == 'supervision':
                    self._json(self.server.supervision.get(self.server.store.supervision_target(parts[2])))
                elif len(parts) == 4 and parts[3] == 'snapshot':
                    self._json(self.server.store.task_snapshot(parts[2]))
                elif len(parts) == 5 and parts[3] == 'git':
                    self._json(self.server.store.git_record(parts[2], parts[4]))
                elif len(parts) == 3:
                    self._json(self.server.store.detail(parts[2]))
                else:
                    raise TaskError('接口不存在', 404)
            else:
                raise TaskError('页面不存在', 404)
        except (BrokenPipeError, ConnectionResetError):
            return  # Navigating away cancels in-flight requests.
        except (TaskError, OSError, ValueError) as exc:
            self._error(exc)

    def do_POST(self):
        try:
            self._check_host()
            if not secrets.compare_digest(self.headers.get('X-Console-Token', '').encode('utf-8'), self.server.csrf.encode('utf-8')):
                raise TaskError('会话已更新，请刷新页面后重试', 403)
            if self.headers.get('Content-Type', '').split(';', 1)[0].strip().lower() != 'application/json':
                raise TaskError('请求必须使用 application/json', 415)
            try:
                length = int(self.headers.get('Content-Length', '0'))
            except ValueError:
                raise TaskError('请求长度不正确') from None
            path = urlsplit(self.path).path
            from console.attachments import MAX_REQUEST
            maximum = MAX_REQUEST if path == '/api/attachments' else 128 * 1024
            if not 0 < length <= maximum:
                raise TaskError('附件请求超过 14 MiB' if path == '/api/attachments' else '请求内容为空或超过 128 KiB', 413)
            self.connection.settimeout(60 if path == '/api/attachments' else 10)
            data = json.loads(self.rfile.read(length))
            if not isinstance(data, dict):
                raise TaskError('请求必须是 JSON 对象')
            if path == '/api/attachments':
                from console.attachments import Attachments
                try:
                    self._json(Attachments(self.server.store.data_dir).upload(data), 201)
                except ValueError as exc:
                    raise TaskError(str(exc)) from exc
            elif path == '/api/tasks':
                if 'supervision' not in data:
                    self._json(self.server.store.create(data), 201)
                else:
                    preferences = self.server.supervision.preferences(data['supervision'])
                    task = self.server.store.create(data, supervision_preferences=preferences)
                    try:
                        task['supervision'] = self.server.supervision.change({'action': 'save', **preferences}, task)
                    except TaskError as exc:
                        task['supervision_error'] = str(exc)
                    self._json(task, 201)
            elif path == '/api/agents/refresh':
                self._json(self.server.store.refresh_agents())
            elif path == '/api/supervision':
                self._json(self.server.supervision.change(data))
            elif path in ('/api/agents/save','/api/agents/install','/api/agents/probe'):
                self._json(self.server.store.agent_settings(path.rsplit('/',1)[1],data),202 if path.endswith('/install') else 200)
            elif path in ('/api/acceptance/scan', '/api/acceptance/preflight'):
                self._json(self.server.store.acceptance_options(data, prepare=path.endswith('/preflight')))
            else:
                parts = path.strip('/').split('/')
                if len(parts) != 4 or parts[:2] != ['api', 'tasks']:
                    raise TaskError('接口不存在', 404)
                if parts[3] == 'directions':
                    self._json(self.server.store.add_direction(parts[2], data), 201)
                elif parts[3] == 'local-preview':
                    self._json(self.server.store.local_preview(parts[2], data))
                elif parts[3] == 'requirement-queue':
                    self._json(self.server.store.queued_requirements(parts[2], data), 201)
                elif parts[3] == 'supervision':
                    self._json(self.server.supervision.change(data, self.server.store.supervision_target(parts[2])))
                elif parts[3] in {'runtime-authorization', 'review-authorization'}:
                    result = self.server.store.action(parts[2], parts[3], data)
                    if result['authorized']:
                        self.server.scan_recovery_soon()
                    self._json(result)
                else:
                    self._json(self.server.store.action(parts[2], parts[3], data))
        except (BrokenPipeError, ConnectionResetError):
            return
        except (TaskError, OSError, ValueError) as exc:
            self._error(exc)

    def _error(self, exc):
        if isinstance(exc, TaskError):
            self._json({'error': str(exc)}, exc.status)
        elif isinstance(exc, (ValueError, UnicodeError)):
            self._json({'error': '请求或任务数据格式不正确'}, 400)
        else:
            self._json({'error': redact(f'读取或写入失败：{exc}')}, HTTPStatus.INTERNAL_SERVER_ERROR)

    def log_message(self, format, *args):
        if args and str(args[1]) not in {'200', '201'}:
            super().log_message(format, *args)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description='auto-monitor 本地 Web 控制台（无需额外依赖）')
    parser.add_argument('--port', type=int, default=8765, help='监听端口，默认 8765')
    parser.add_argument('--cwd', type=Path, default=Path.cwd(), help='新建任务的默认项目目录')
    parser.add_argument('--data-dir', type=Path, help='任务定义和运行记录目录，默认 <cwd>/.auto-monitor/console')
    parser.add_argument('--runs-dir', type=Path, action='append', default=[], help='额外扫描的已有运行目录，可重复指定')
    return parser


def main(argv=None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if sys.platform != 'linux':
        print('控制台仅支持 Linux 平台（需要 /proc、POSIX 进程组和文件锁）', file=sys.stderr)
        return 2
    import fcntl
    cwd = args.cwd.expanduser().resolve()
    if not cwd.is_dir() or not 0 <= args.port <= 65535:
        parser.error('项目目录必须存在，端口必须在 0 到 65535 之间')
    data_dir = (args.data_dir or console_data_dir(cwd)).expanduser().resolve()
    data_dir.mkdir(parents=True, exist_ok=True, mode=0o700)
    # One writer per catalog; multiple HTTP request threads use the store's RLock.
    with (data_dir / 'console.lock').open('a') as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print('该数据目录已有控制台运行，请使用原实例或另一个 --data-dir', file=sys.stderr)
            return 1
        store = TaskStore(data_dir, cwd, args.runs_dir)
        store.refresh_agents()
        try:
            with ConsoleServer(('127.0.0.1', args.port), store) as server:
                port = server.server_address[1]
                process_file = data_dir / 'console-process.json'
                write_json(process_file, {'identity': process_identity(os.getpid()), 'port': port,
                           'cwd': str(cwd), 'data_dir': str(data_dir),
                           'runs_dirs': [str(path.expanduser().resolve()) for path in args.runs_dir]}, durable=True)
                # Finish any current dispatch before shutting down the HTTP loop.
                previous_term = None
                if threading.current_thread() is threading.main_thread():
                    previous_term = signal.signal(signal.SIGTERM, lambda *_:
                        threading.Thread(target=server.shutdown, daemon=True).start())
                try:
                    print(f'控制台已启动：http://127.0.0.1:{port}', flush=True)
                    print(f'任务数据：{data_dir}', flush=True)
                    store.recover_tasks()
                    server._next_recovery_scan = time.monotonic() + 30
                    server.serve_forever(poll_interval=0.5)
                finally:
                    if previous_term is not None:
                        signal.signal(signal.SIGTERM, previous_term)
                    process_file.unlink(missing_ok=True)
        except KeyboardInterrupt:
            print('\n控制台已关闭，已启动的任务继续执行。')
        except OSError as exc:
            print(f'控制台启动失败：{exc}', file=sys.stderr)
            return 1
    return 0
