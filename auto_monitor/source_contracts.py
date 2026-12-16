# AM-CONTRACT C4: 输入UTF8源码字节及文件名；返回注释样式和固定偏移；去掉未使用的解码结果变量但保留UTF8验证；数据无效仍抛ValueError或UnicodeError；解释器及样式由共享合同推导，无源码写入；验收：CLEAN1
# AM-CONTRACT F1: 输入UTF8源码字节及项目相对文件名；返回注释起止符和固定插入字节偏移；保护BOM、完整shebang及语言声明；未知语法、无换行声明或非规范布局抛ValueError；纯函数不改源码；验收：FIX1
# AM-CONTRACT F2: 输入源码字节及文件名；返回完整原文摘要和真实文件头契约行列表；仅剔除固定插入点连续契约块，偏移及其他字节计入摘要；非法续行、分隔符、注释注入抛ValueError；不修改输入；验收：FIX1
# AM-CONTRACT F3: 输入源码字节、文件名、函数编号和契约正文；返回该语言的完整单行契约注释；要求编号与正文非空且不能改变注释边界或编码声明；不合法抛ValueError；无I/O；验收：FIX1
"""Exact source preservation around a bounded contract-comment header."""
import hashlib
import json
from pathlib import Path
import re
import shlex

CONTRACT = json.loads(Path(__file__).with_name('development_sequence_contract.json').read_text())
PROFILES = CONTRACT['comment_styles']


def _layout(source, name):
    source.decode('utf-8')
    extension = Path(name).suffix.lower()
    style = next((row for row in PROFILES if extension in row['extensions']), None)
    bom = 3 if source.startswith(b'\xef\xbb\xbf') else 0
    first = source[bom:].split(b'\n', 1)[0]
    if style is None and not extension and first.startswith(b'#!'):
        words = shlex.split(first[2:].decode('utf-8'))
        command = Path(words.pop(0)).name.lower() if words else ''
        if command == 'env':
            if words and words[0] == '-S':
                words.pop(0)
            while words and '=' in words[0] and not words[0].startswith('-'):
                words.pop(0)
            command = Path(words[0]).name.lower() if words else ''
        interpreter = command.rstrip('0123456789.')
        if interpreter in CONTRACT['hash_interpreters']:
            style = next(row for row in PROFILES if row['prefix'] == '#')
    if style is None:
        raise ValueError('源码契约不支持该注释语法，请在框架阶段准备已支持的源码：' + name)
    offset = bom
    if first.startswith(b'#!') and not first.startswith(b'#!['):
        end = source.find(b'\n', bom)
        if end < 0:
            raise ValueError('源码 shebang 须为完整换行行：' + name)
        offset = end + 1
    if extension in ('.py', '.pyi', '.rb'):
        position = bom
        for _ in range(2):
            end = source.find(b'\n', position)
            line = source[position:end + 1] if end >= 0 else source[position:]
            if re.match(rb'^[ \t\f]*#.*?coding[:=][ \t]*[-_.a-zA-Z0-9]+', line):
                if end < 0:
                    raise ValueError('源码编码声明须为完整换行行：' + name)
                offset = end + 1
            if end < 0 or not (line.lstrip().startswith(b'#') or not line.strip()):
                break
            position = end + 1
    opening = style.get('opening', '')
    if opening:
        end = source.find(b'\n', offset)
        line = source[offset:].decode('utf-8').split('\n', 1)[0].strip()
        valid = line == opening if opening == '<?php' else line.startswith('<?xml ') and line.endswith('?>')
        if not valid or end < 0:
            raise ValueError('源码语言声明须独立成完整首行：' + name)
        offset = end + 1
    return style['prefix'], style['suffix'], offset


def inspect_contracts(source, name):
    prefix, suffix, offset = _layout(source, name)
    position, lines = offset, []
    start = (prefix + ' AM-CONTRACT ').encode()
    while source[position:].startswith(start):
        end = source.find(b'\n', position)
        if end < 0:
            raise ValueError('契约注释须以换行结束')
        line = source[position:end].decode('utf-8').removesuffix('\r')
        if suffix and not line.endswith(suffix):
            raise ValueError('契约注释终止符不完整')
        payload = line[len(prefix) + 1:len(line) - len(suffix) if suffix else None]
        if (any(char in payload for char in '\0\r\n\x85\u2028\u2029')
                or payload.rstrip().endswith(('\\', '??/'))
                or suffix and suffix.strip() in payload
                or prefix == '<!--' and '--' in payload
                or Path(name).suffix.lower() == '.php' and '?>' in payload
                or prefix == '#' and re.search(r'coding[:=]\s*[-_.a-zA-Z0-9]+', payload)):
            raise ValueError('契约注释不能包含换行、续行、注释终止符或编码声明')
        lines.append(line)
        position = end + 1
    normalized = str(offset).encode() + b'\0' + source[:offset] + source[position:]
    return hashlib.sha256(normalized).hexdigest(), lines


def marker(source, name, identifier, comment):
    prefix, suffix, offset = _layout(source, name)
    if not identifier.strip() or not comment.strip():
        raise ValueError('函数契约编号和正文不能为空')
    result = f'{prefix} AM-CONTRACT {identifier}: {comment}{suffix}'
    # Validate the generated line at the same fixed insertion point.
    if result not in inspect_contracts(source[:offset] + result.encode() + b'\n' + source[offset:], name)[1]:
        raise ValueError('契约注释不能占用语言声明或跨越多行')
    return result
