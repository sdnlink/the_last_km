"""Exact byte preservation, header boundaries and source declaration regressions."""
import unittest
from auto_monitor import source_contracts as contracts


class SourceContractTests(unittest.TestCase):
    def test_supported_headers_preserve_all_original_bytes(self):
        examples = [
            ('app.py', b'def value():\n    return """\n# content\n"""\n'),
            ('app.py', b'\xef\xbb\xbf#!/usr/bin/python3\n# coding: utf-8\ndef value(): pass\n'),
            ('app.py', b'# note\n# coding: utf-8\ndef value(): pass\n'),
            ('app.rb', b'# coding: utf-8\ndef value; end\n'),
            ('app.sh', b'#!/bin/sh\nvalue() { :; }\n'),
            ('app.bash', b'value() { :; }\n'),
            ('script', b'#!/usr/bin/env python3\nprint(1)\n'),
            ('app.rs', b'#![allow(dead_code)]\nfn value() {}\n'),
            ('app.rs', b'\xef\xbb\xbf#!/bin/rust-script\nfn value() {}\n'),
            ('app.rs', b'fn value() { let x = r#"\n// content\n"#; }\n'),
            ('app.js', b'const value = `\n// content\n`;\n'),
            ('app.cpp', b'// original comment\\\nint hidden = 1;\n'),
            ('app.lua', b'local value = [[\n-- content\n]]\n'),
            ('app.sql', b"select '-- content';\n"),
            ('app.css', b'body { color: red; }\n'),
            ('app.html', b'<!doctype html>\n<p>value</p>\n'),
            ('app.xml', b'<?xml version="1.0"?>\n<value/>\n'),
            ('app.php', b'<?php\nfunction value() {}\n'),
            ('app.php', b'#!/usr/bin/env php\n<?php\nfunction value() {}\n'),
        ]
        for name, source in examples:
            with self.subTest(name=name, source=source):
                before, _ = contracts.inspect_contracts(source, name)
                marker = contracts.marker(source, name, 'value', 'preserve inputs and outputs')
                _, _, offset = contracts._layout(source, name)
                changed = source[:offset] + (marker + '\n' + marker + '\n').encode() + source[offset:]
                after, lines = contracts.inspect_contracts(changed, name)
                self.assertEqual(before, after)
                self.assertEqual(lines, [marker, marker])
                self.assertNotEqual(before, contracts.inspect_contracts(changed + b'changed', name)[0])

    def test_bad_layouts_and_unsafe_contract_text_are_rejected(self):
        for name, source in [
            ('app.unknown', b'code'), ('script', b'print(1)'), ('app.py', b'\xff'),
            ('app.sh', b'#!/bin/sh'), ('app.py', b'# coding: utf-8'),
            ('app.php', b'<?php function x() {}\n'), ('app.php', b'<?php'),
            ('app.xml', b'<?xml\nversion="1.0"?>'), ('app.xml', b'<?xml version="1.0"?>'),
        ]:
            with self.subTest(name=name, source=source), self.assertRaises((ValueError, UnicodeError)):
                contracts.inspect_contracts(source, name)
        for name, source, comment in [
            ('app.py', b'def value(): pass\n', c) for c in
            ['bad\0text','bad\rtext','bad\ntext','bad\x85text','bad\u2028text','bad\u2029text', 'tail\\', 'tail??/', 'coding=utf8']
        ] + [('app.css', b'body{}\n', 'close */ inject'), ('app.html', b'<p/>\n', 'bad--comment')]:
            with self.subTest(name=name, comment=comment), self.assertRaises(ValueError):
                contracts.marker(source, name, 'value', comment)
        for identifier, comment in [('', 'text'), ('value', ' ')]:
            with self.assertRaises(ValueError):
                contracts.marker(b'fn value() {}\n', 'app.rs', identifier, comment)
        for name, source in [('app.rs', b'// AM-CONTRACT id: missing newline'),
                             ('app.css', b'/* AM-CONTRACT id: missing close\n')]:
            with self.assertRaises(ValueError): contracts.inspect_contracts(source, name)

    def test_actual_interpreter_and_php_close_tag_boundaries(self):
        from unittest.mock import patch
        for source in [b'#!/usr/bin/env -S node --conditions=python\nconsole.log(1);\n',
                       b'#!/usr/bin/env -S',b'#!\n',b'#!/usr/bin/env\n',
                       b'#!/usr/bin/env -u python node\nconsole.log(1);\n',
                       b'#!/usr/bin/env "unclosed\n']:
            with self.subTest(source=source),self.assertRaises(ValueError):
                contracts.inspect_contracts(source,'script')
        for source in [b'#!/usr/bin/python3.12 -O\nprint(1)\n',
                       b'#!/usr/bin/env -S python3 -O\nprint(1)\n',
                       b'#!/usr/bin/env NAME=value python3\nprint(1)\n']:
            expected=contracts.inspect_contracts(source,'script')
            with patch.object(contracts,'PROFILES',list(reversed(contracts.PROFILES))):
                self.assertEqual(contracts.inspect_contracts(source,'script'),expected)
                self.assertTrue(contracts.marker(source,'script','value','text').startswith('# AM-CONTRACT'))
        with self.assertRaises(ValueError):
            contracts.marker(b'<?php\nfunction value(){}\n','app.php','value','?> injected HTML')

    def test_original_comments_strings_and_directive_positions_are_bound(self):
        examples = [
            ('app.py', b'def value():\n return """\n# before\n"""\n', b'# before', b'# changed'),
            ('app.rs', b'fn value() { let x = r#"\n// before\n"#; }\n', b'// before', b'// changed'),
            ('app.py', b'# old comment\ndef value(): pass\n', b'# old', b'# changed'),
        ]
        for name, source, before, after in examples:
            self.assertNotEqual(contracts.inspect_contracts(source, name)[0], contracts.inspect_contracts(source.replace(before, after), name)[0])
        for name, source in [('app.sh', b'#!/bin/sh\nvalue() { :; }\n'),
                             ('app.py', b'# coding: utf-8\ndef value(): pass\n')]:
            marker = contracts.marker(source, name, 'value', 'text').encode() + b'\n'
            self.assertNotEqual(contracts.inspect_contracts(source, name)[0], contracts.inspect_contracts(marker + source, name)[0])
        source = b'// continued\\\nint hidden;\n'
        marker = contracts.marker(source, 'app.cpp', 'value', 'text').encode() + b'\n'
        changed = source.replace(b'\n', b'\n' + marker, 1)
        self.assertNotEqual(contracts.inspect_contracts(source, 'app.cpp')[0], contracts.inspect_contracts(changed, 'app.cpp')[0])
        self.assertEqual(contracts.inspect_contracts(changed, 'app.cpp')[1], [])
