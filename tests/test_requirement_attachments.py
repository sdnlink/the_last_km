import base64
import io
import json
import os
from pathlib import Path
import shutil
import tempfile
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile
from http.client import HTTPConnection

from auto_monitor.directions import Directions
from auto_monitor.requirement_files import active
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from console.attachments import Attachments, MAX_REQUEST
from console.server import ConsoleServer
from console.tasks import TaskStore, TaskError
from tests.support import task, _verdict
from tests.test_protocol_pipeline import ProtocolProvider, message

PNG = base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+j3ioAAAAASUVORK5CYII=')


class RequirementAttachmentTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.project = self.root / 'project'
        self.project.mkdir()
        environment = patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root / 'state')})
        environment.start()
        self.addCleanup(environment.stop)
        self.store = TaskStore(self.root / 'console', self.project)
        self.files = Attachments(self.store.data_dir)

    def upload(self, name='需求.txt', data='增加区域筛选和威胁统计'.encode()):
        return self.files.upload({'name': name, 'content': base64.b64encode(data).decode()})

    def create(self, **extra):
        return self.store.create({'title': '附件任务', 'requirement': '原始要求', **extra})

    def test_attachment_only_create_keeps_original_and_full_text_across_restart(self):
        text = '首页展示客户关注区域\n' * 3000
        uploaded = self.upload('安全运营需求.md', text.encode())
        result = self.create(title='', requirement='', attachments=[uploaded['id']])
        self.assertEqual(result['title'], '安全运营需求')
        self.assertIn('安全运营需求.md', result['requirement'])
        record = result['attachments'][0]
        self.assertEqual(Path(record['path']).read_bytes(), text.encode())
        self.assertEqual(Path(record['text_path']).read_text(), text.strip())
        shutil.rmtree(self.files.root)
        restored = TaskStore(self.store.data_dir, self.project).detail(result['id'])
        self.assertEqual(restored['attachments'], result['attachments'])
        self.assertTrue(Path(restored['attachments'][0]['path']).is_file())

    def test_amendment_and_queue_keep_files_scoped_and_do_not_dispatch_future_files(self):
        first, second = self.create(), self.create(title='其他任务')
        initial = self.upload('调整.docx', self.office('word/document.xml', '<w:document xmlns:w="word"><w:body><w:p><w:r><w:t>组织隔离</w:t></w:r></w:p></w:body></w:document>'))
        amendment = self.store.add_direction(first['id'], {'text': '', 'attachments': [initial['id']]})
        self.assertIn('调整.docx', amendment['directions'][0]['text'])
        later = self.upload('排队.png', PNG)
        queued = self.store.queued_requirements(first['id'], {'text': '', 'attachments': [later['id']]})
        self.assertEqual(len(queued['waiting']), 1)
        host = SimpleNamespace(run_dir=Path(first['run_dir']), active_queued_requirement=None,
                               directions=Directions(Path(first['run_dir'])))
        self.assertEqual([r['id'] for r in active(host)], [initial['id']])
        host.active_queued_requirement = queued['waiting'][0]
        self.assertEqual({r['id'] for r in active(host)}, {initial['id'], later['id']})
        self.assertFalse(self.store.detail(second['id'])['attachments'])
        self.assertFalse(self.store.detail(second['id'])['directions'])
        self.store.queued_requirements(first['id'], {'position': 'current', 'attachments': [later['id']]})
        self.assertEqual(len(self.store.detail(first['id'])['directions']), 2)

    @staticmethod
    def office(name, text):
        output = io.BytesIO()
        with zipfile.ZipFile(output, 'w') as archive:
            archive.writestr(name, text)
        return output.getvalue()

    def test_document_text_formats_preserve_paragraphs_sheets_and_chinese_encoding(self):
        for encoding in ('utf-8', 'utf-16', 'gb18030'):
            self.assertEqual(self.upload('需求.txt', '客户区域\n组织归属'.encode(encoding))['preview'], '客户区域\n组织归属')
        docx = self.office('word/document.xml', '<w:document xmlns:w="word"><w:p><w:r><w:t>区域</w:t></w:r></w:p><w:p><w:r><w:t>IP范围</w:t></w:r></w:p></w:document>')
        self.assertIn('区域\nIP范围', self.upload('需求.docx', docx)['preview'])
        pptx = self.office('ppt/slides/slide1.xml', '<a:sld xmlns:a="slide"><a:p><a:r><a:t>可视化大屏</a:t></a:r></a:p></a:sld>')
        self.assertIn('可视化大屏', self.upload('设计.pptx', pptx)['preview'])
        xlsx = io.BytesIO()
        with zipfile.ZipFile(xlsx, 'w') as archive:
            archive.writestr('xl/worksheets/sheet1.xml', '<x:worksheet xmlns:x="sheet"><x:row><x:c r="A1" t="s"><x:v>0</x:v></x:c></x:row></x:worksheet>')
            archive.writestr('xl/sharedStrings.xml', '<x:sst xmlns:x="sheet"><x:si><x:t>组织归属</x:t></x:si></x:sst>')
        self.assertIn('A1: 组织归属', self.upload('要求.xlsx', xlsx.getvalue())['preview'])

    def test_invalid_and_expired_uploads_cannot_modify_existing_requirements(self):
        current = self.create()
        for name, data in [('../bad.txt', b'bad'), ('run.py', b'print(1)'), ('empty.txt', b''),
                           ('fake.png', b'not an image'), ('bad.docx', b'not a zip')]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                self.upload(name, data)
        for ids in [['../outside'], ['a'*32], ['b'*32]*2, 'not-a-list', ['a'*32]*9]:
            with self.subTest(ids=ids), self.assertRaises((TaskError, ValueError)):
                self.store.add_direction(current['id'], {'text': '新要求', 'attachments': ids})
        self.assertFalse(self.store.detail(current['id'])['directions'])
        self.assertFalse(self.store.queued_requirements(current['id'])['waiting'])

    def test_unsubmitted_drafts_expire_but_bound_requirements_remain(self):
        uploaded = self.upload()
        current = self.create(attachments=[uploaded['id']])
        draft = self.files.root / uploaded['id']
        os.utime(draft, (0, 0))
        self.upload('another.txt', b'next')
        self.assertFalse(draft.exists())
        record = self.store.detail(current['id'])['attachments'][0]
        self.assertTrue(Path(record['path']).exists())

    def test_migration_retains_initial_amendment_and_queued_files_without_old_task(self):
        source = self.create(attachments=[self.upload()['id']])
        adjustment = self.store.add_direction(source['id'], {'attachments': [self.upload('adjust.png', PNG)['id']]})
        queue = self.store.queued_requirements(source['id'], {'attachments': [self.upload('later.txt', b'later')['id']]})
        old_run = Path(source['run_dir'])
        new_run = self.root / 'migrated-run'
        directions, waiting = self.files.migrate(old_run, new_run, adjustment['directions'], queue['waiting'])
        shutil.rmtree(old_run)
        shutil.rmtree(self.files.root)
        write_json(new_run / 'directions.json', {'messages': directions})
        host = SimpleNamespace(run_dir=new_run, active_queued_requirement=waiting[0], directions=Directions(new_run))
        records = active(host)
        self.assertEqual(len(records), 3)
        self.assertTrue(all(Path(row['path']).is_relative_to(new_run) for row in records))

    @unittest.skipUnless(shutil.which('pdftotext') and shutil.which('pdftoppm'), '需要 poppler 本地工具')
    def test_pdf_text_and_scanned_pages_are_saved_for_actual_reading(self):
        def pdf(content):
            objects = [b'<< /Type /Catalog /Pages 2 0 R >>', b'<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
                       b'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>',
                       b'<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
                       b'<< /Length '+str(len(content)).encode()+b' >>\nstream\n'+content+b'\nendstream']
            data=b'%PDF-1.4\n';offsets=[0]
            for number, obj in enumerate(objects, 1):
                offsets.append(len(data));data+=str(number).encode()+b' 0 obj\n'+obj+b'\nendobj\n'
            offset=len(data)
            data+=b'xref\n0 6\n0000000000 65535 f \n'+b''.join(f'{pos:010d} 00000 n \n'.encode() for pos in offsets[1:])
            return data+b'trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n'+str(offset).encode()+b'\n%%EOF\n'
        text = self.upload('requirements.pdf', pdf(b'BT /F1 12 Tf 20 100 Td (Show network threats) Tj ET'))
        self.assertIn('Show network threats', text['preview'])
        scanned = self.upload('scan.pdf', pdf(b'0 0 100 100 re S'))
        self.assertTrue(scanned['images'])
        record = self.files.bind([scanned['id']], self.root/'scan-run')[0]
        self.assertTrue(Path(record['image_paths'][0]).read_bytes().startswith(b'\x89PNG'))

    def test_images_reach_native_vision_and_full_documents_reach_protocol_roles(self):
        for operation in ("validate_plan", "prepare", "check"):
            self.enterContext(patch("auto_monitor.development_sequence." + operation, return_value=None))
        picture = self.upload('首页.png', PNG)
        document = self.upload()
        run = self.root / 'run'
        records = self.files.bind([picture['id'], document['id']], run)
        write_json(run / 'requirement-attachments.json', {'attachments': records})
        (self.project / 'app.py').write_text('def parse_input(): return 42\n')
        final = {**task('FINAL', 'app.py', scope='requirement'),
                 'criterion_ids': ['main:1'], 'boundaries': ['按附件实现。']}
        observed = []
        case = self
        class VisionProvider(ProtocolProvider):
            def start_command(self, prompt_file, cwd, schema_file, **kwargs):
                extra = list(kwargs.get('extra_args', []))
                case.assertIn('--image', extra)
                image = extra[extra.index('--image')+1]
                case.assertEqual(Path(image).read_bytes(), PNG)
                context = json.JSONDecoder().raw_decode(prompt_file.read_text().split('本轮结构化输入：\n', 1)[1])[0]
                attached = context['requirement_attachments']
                case.assertEqual(len(attached), 2)
                case.assertIn('增加区域筛选', Path(attached[1]['text_path']).read_text())
                observed.append(context['stage'])
                return super().start_command(prompt_file, cwd, schema_file, **kwargs)
        worker = VisionProvider('codex', [message('submit')])
        reviewer = VisionProvider('codex', [message('dispatch', plan=[final], modules=_verdict('continue')['modules']),
                                           message('accept', module_ids=['main'])])
        report = Supervisor(RunConfig('根据上传附件实施', self.project, worker, reviewer=reviewer,
            workflow='review-first', pipeline_mode='protocol', function_dispatch=True, full_function_plan=True,
            run_dir=run, git_history='off', retry_delay_s=0, max_rounds=4), log=lambda _: None).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertIn('plan', observed)
        self.assertIn('execute', observed)
        self.assertIn('review', observed)

    def test_http_upload_checks_token_size_and_task_ownership(self):
        with ConsoleServer(('127.0.0.1', 0), self.store) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                port = server.server_address[1]
                def request(method, path, body=None, token=server.csrf, length=None):
                    connection = HTTPConnection('127.0.0.1', port, timeout=10)
                    headers = {'Content-Type': 'application/json', 'X-Console-Token': token}
                    encoded = json.dumps(body).encode() if body is not None else None
                    if length is not None:
                        headers['Content-Length'] = str(length)
                    connection.request(method, path, encoded, headers)
                    response = connection.getresponse()
                    result = response.read()
                    status = response.status
                    connection.close()
                    return status, result
                payload = {'name': '需求.md', 'content': base64.b64encode('正文'.encode()).decode()}
                self.assertEqual(request('POST', '/api/attachments', payload, token='bad')[0], 403)
                self.assertEqual(request('POST', '/api/attachments', {}, length=MAX_REQUEST+1)[0], 413)
                status, result = request('POST', '/api/attachments', payload)
                self.assertEqual(status, 201)
                record = json.loads(result)
                first = self.create(attachments=[record['id']])
                second = self.create()
                self.assertEqual(request('GET', f'/api/tasks/{first["id"]}/attachment?id={record["id"]}'), (200, '正文'.encode()))
                self.assertEqual(request('GET', f'/api/tasks/{second["id"]}/attachment?id={record["id"]}')[0], 404)
            finally:
                server.shutdown()
                thread.join(timeout=5)
