"""Bounded, immutable requirement uploads shared by all task input flows."""
import base64
import binascii
from datetime import datetime, timezone
import hashlib
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import uuid
import zipfile
import zlib
from xml.etree import ElementTree

from auto_monitor.storage import write_json

MAX_FILE = 10 * 1024 * 1024
MAX_REQUEST = 14 * 1024 * 1024
MAX_FILES = 8
MAX_TEXT = 512 * 1024
TEXT_TYPES = {'.txt', '.md', '.csv', '.json', '.yaml', '.yml', '.log', '.rst'}
IMAGE_TYPES = {'.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg',
               '.webp': 'image/webp', '.gif': 'image/gif'}
OFFICE_TYPES = {'.docx', '.pptx', '.xlsx'}


def _xml(data):
    if b'<!DOCTYPE' in data.upper() or b'<!ENTITY' in data.upper():
        raise ValueError('文档包含不支持的 XML 实体，请另存为普通文档后上传。')
    return ElementTree.fromstring(data)


def extract_office(data, suffix):
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        if sum(item.file_size for item in archive.infolist()) > 32 * 1024 * 1024:
            raise ValueError('文档解压后超过 32 MiB，请拆分文件后上传。')
        names = archive.namelist()
        if suffix == '.docx':
            names = [n for n in names if n == 'word/document.xml' or re.fullmatch(r'word/(header|footer)\d+\.xml', n)]
        elif suffix == '.pptx':
            names = sorted((n for n in names if re.fullmatch(r'ppt/slides/slide\d+\.xml', n)),
                           key=lambda n: int(re.search(r'(\d+)\.xml', n)[1]))
        else:
            names = [n for n in names if n == 'xl/sharedStrings.xml' or re.fullmatch(r'xl/worksheets/sheet\d+\.xml', n)]
        chunks, shared = [], []
        for name in names:
            root = _xml(archive.read(name))
            if name == 'xl/sharedStrings.xml':
                shared = [''.join(e.text or '' for e in row.iter() if e.tag.endswith('}t')) for row in root]
        for name in names:
            if name == 'xl/sharedStrings.xml':
                continue
            root = _xml(archive.read(name))
            if suffix == '.xlsx':
                rows = []
                for row in root.iter():
                    if not row.tag.endswith('}row'):
                        continue
                    cells = []
                    for cell in row:
                        value = ''.join(e.text or '' for e in cell.iter() if e.tag.endswith(('}v', '}t')))
                        if cell.get('t') == 's':
                            value = shared[int(value)]
                        cells.append(f'{cell.get("r", "")}: {value}')
                    rows.append('\t'.join(cells))
                chunks.append(name + '\n' + '\n'.join(rows))
            else:
                # Keep paragraph and table-cell boundaries instead of joining all text.
                paragraphs = []
                for paragraph in root.iter():
                    if paragraph.tag.endswith('}p'):
                        paragraphs.append(''.join(e.text or '' for e in paragraph.iter() if e.tag.endswith('}t')))
                chunks.append(name + '\n' + '\n'.join(paragraphs))
        return '\n\n'.join(chunks).strip()


def _image(data, suffix):
    valid = ((suffix == '.png' and data.startswith(b'\x89PNG\r\n\x1a\n'))
             or (suffix in {'.jpg', '.jpeg'} and data.startswith(b'\xff\xd8\xff'))
             or (suffix == '.webp' and data[:4] == b'RIFF' and data[8:12] == b'WEBP')
             or (suffix == '.gif' and data[:6] in {b'GIF87a', b'GIF89a'}))
    if not valid:
        raise ValueError('图片内容与扩展名不一致，请上传有效图片。')


class Attachments:
    def __init__(self, data_dir):
        self.root = Path(data_dir) / 'uploads'

    def upload(self, payload):
        name, encoded = payload.get('name'), payload.get('content')
        if (not isinstance(name, str) or not 0 < len(name) <= 200 or name != Path(name).name
                or any(ord(c) < 32 or c in '/\\' for c in name)):
            raise ValueError('附件名称无效，请使用不包含路径的文件名。')
        suffix = Path(name).suffix.lower()
        if suffix not in TEXT_TYPES | IMAGE_TYPES.keys() | OFFICE_TYPES | {'.pdf'}:
            raise ValueError('不支持此文件类型，请上传图片、PDF、DOCX、PPTX、XLSX 或文本文件。')
        if not isinstance(encoded, str) or len(encoded) > (MAX_FILE + 2) // 3 * 4:
            raise ValueError('单个附件不能超过 10 MiB。')
        try:
            data = base64.b64decode(encoded, validate=True)
        except (ValueError, binascii.Error) as exc:
            raise ValueError('附件内容不是有效的 Base64。') from exc
        if not data or len(data) > MAX_FILE:
            raise ValueError('附件为空或超过 10 MiB。')
        self.root.mkdir(parents=True, exist_ok=True, mode=0o700)
        # Only abandoned drafts expire. Bound originals live with task evidence.
        cutoff = datetime.now(timezone.utc).timestamp() - 86400
        for path in self.root.iterdir():
            if re.fullmatch(r'[0-9a-f]{32}', path.name) and not path.is_symlink() and path.is_dir() and path.stat().st_mtime < cutoff:
                shutil.rmtree(path)
        ident = uuid.uuid4().hex
        destination = self.root / ident
        with tempfile.TemporaryDirectory(prefix='.upload-', dir=self.root) as tmp:
            staging = Path(tmp)
            original = staging / ('original' + suffix)
            original.write_bytes(data)
            text, images, note = '', [], ''
            if suffix in IMAGE_TYPES:
                _image(data, suffix)
                images = [original.name]
                note = '图片将在任务规划时由 AI 识别其中的文字、布局和需求。'
            elif suffix in TEXT_TYPES:
                encodings = ('utf-16',) if data.startswith((b'\xff\xfe', b'\xfe\xff')) else ('utf-8-sig', 'gb18030')
                for encoding in encodings:
                    try:
                        text = data.decode(encoding)
                        break
                    except UnicodeError:
                        continue
                if not text or '\0' in text:
                    raise ValueError('文本编码无法识别，请另存为 UTF-8 后上传。')
            elif suffix in OFFICE_TYPES:
                try:
                    text = extract_office(data, suffix)
                except (zipfile.BadZipFile, KeyError, ElementTree.ParseError, IndexError, ValueError,
                        RuntimeError, NotImplementedError, zlib.error) as exc:
                    raise ValueError('Office 文档无法读取，请确认格式正确且未加密：' + str(exc)) from exc
                note = '已提取段落、表格或单元格文字；嵌入的图片请另行上传，确保视觉需求也能被识别。'
            else:
                if not data.startswith(b'%PDF-'):
                    raise ValueError('文件不是有效的 PDF。')
                if not shutil.which('pdftotext'):
                    raise ValueError('PDF 识别需要 pdftotext，请安装 poppler-utils 后重试。')
                output = staging / 'extracted.txt'
                try:
                    result = subprocess.run(['pdftotext', '-layout', str(original), str(output)],
                                            capture_output=True, timeout=30)
                    if result.returncode:
                        raise ValueError('PDF 无法解析，请确认文件未加密或损坏。')
                    if output.stat().st_size > MAX_TEXT:
                        raise ValueError('文档文字超过 512 KiB，请拆分文件后上传。')
                    text = output.read_text(encoding='utf-8').strip()
                    if not text:
                        if not shutil.which('pdftoppm') or not shutil.which('pdfinfo'):
                            raise ValueError('扫描 PDF 需要 pdftoppm 和 pdfinfo，请安装 poppler-utils 后重试。')
                        info = subprocess.run(['pdfinfo', str(original)], capture_output=True, timeout=10)
                        pages = re.search(rb'Pages:\s+(\d+)', info.stdout)
                        if info.returncode or not pages or int(pages[1]) > 8:
                            raise ValueError('扫描 PDF 一次最多识别 8 页，请拆分后上传。')
                        result = subprocess.run(['pdftoppm', '-png', '-scale-to', '1600', str(original),
                                                 str(staging / 'page')], capture_output=True, timeout=45)
                        images = [p.name for p in sorted(staging.glob('page-*.png'))]
                        if result.returncode or not images:
                            raise ValueError('扫描 PDF 转换失败，请将页面另存为图片后上传。')
                        note = '扫描 PDF 已转换为图片，将在任务规划时由 AI 识别。'
                except subprocess.TimeoutExpired as exc:
                    raise ValueError('PDF 识别超时，请拆分文件后重试。') from exc
            text = text.strip()
            if len(text.encode('utf-8')) > MAX_TEXT:
                raise ValueError('文档文字超过 512 KiB，请拆分文件后上传。')
            if not text and not images:
                raise ValueError('文档中没有可提取的文字，请将内容或页面截图后上传。')
            (staging / 'extracted.txt').write_text(text, encoding='utf-8')
            record = {'id': ident, 'name': name, 'size': len(data), 'sha256': hashlib.sha256(data).hexdigest(),
                      'at': datetime.now(timezone.utc).isoformat(), 'original': original.name,
                      'images': images, 'text_length': len(text), 'preview': text[:2000], 'note': note}
            write_json(staging / 'metadata.json', record, durable=True)
            staging.rename(destination)
            staging.mkdir()  # TemporaryDirectory owns only its original staging name.
        return record

    def selected(self, ids, run=None):
        if not isinstance(ids, list) or len(ids) > MAX_FILES or any(not isinstance(i, str) or not re.fullmatch(r'[0-9a-f]{32}', i) for i in ids) or len(set(ids)) != len(ids):
            raise ValueError('附件编号无效；每次最多上传 8 个不同文件。')
        records = []
        for ident in ids:
            folder = self.root / ident
            bound = Path(run) / 'requirement-files' / ident if run else None
            if bound and bound.is_dir():
                folder = bound
            if folder.is_symlink() or not folder.is_dir():
                raise ValueError('附件已过期或不存在，请重新上传。')
            record = json.loads((folder / 'metadata.json').read_text())
            records.append((folder, record))
        return records

    def bind(self, ids, run):
        result = []
        for source, record in self.selected(ids, run):
            target = Path(run) / 'requirement-files' / record['id']
            if source != target:
                target.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
                if not target.exists():
                    shutil.copytree(source, target)
            result.append({**{k: v for k, v in record.items() if k != 'preview'}, 'path': str(target / record['original']),
                           'text_path': str(target / 'extracted.txt'),
                           'image_paths': [str(target / name) for name in record['images']]})
        return result

    def migrate(self, source_run, run, directions, queue):
        """Copy retained inputs before an old task can be archived/deleted."""
        from auto_monitor.directions import Directions
        old = Directions(source_run)
        initial = old.read('requirement-attachments.json').get('attachments', [])
        initial = [*initial, *(old.read('state.json', 32 * 1024 * 1024).get('active_queued_requirement') or {}).get('attachments', [])]
        records = [*initial, *(r for item in [*directions, *queue] for r in item.get('attachments', []))]
        ids = list(dict.fromkeys(item['id'] for item in records))
        relocated = {}
        for ident in ids:
            source = Path(source_run) / 'requirement-files' / ident
            # Validate this file belongs to the source run, even when the draft
            # upload has already expired.
            selected, _ = self.selected([ident], source_run)[0]
            if selected != source:
                raise ValueError('原任务附件缺失，迁移已保留原现场。')
            target = Path(run) / 'requirement-files' / ident
            target.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
            shutil.copytree(source, target)
            relocated[ident] = self.bind([ident], run)[0]
        def rewrite(items):
            return [{**item, **({'attachments': [relocated[r['id']] for r in item['attachments']]}
                               if item.get('attachments') else {})} for item in items]
        if initial:
            write_json(Path(run) / 'requirement-attachments.json',
                       {'attachments': list({r['id']: relocated[r['id']] for r in initial}.values())}, durable=True)
        return rewrite(directions), rewrite(queue)


def requirement_text(text, records, limit):
    if not records:
        return text
    lines = ['请根据以下附件中的文字、图片和设计说明识别需求，再规划、实施并验证：']
    for item in records:
        lines.append(f'- {item["name"]}')
    result = ((text.strip() + '\n\n') if text.strip() else '') + '\n'.join(lines)
    if len(result) > limit:
        raise ValueError(f'正文与附件说明超过 {limit} 字，请缩短正文后重试。')
    return result
