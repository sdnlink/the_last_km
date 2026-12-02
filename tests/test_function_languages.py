"""Behavioral scope checks, using native grammars without compiling project code."""
import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import function_languages
from auto_monitor.workspace import file_snapshot


SAMPLES = {
    'typescript': ('sample.ts', 'Api.Service.run',
        'namespace Api { export class Service { run(x: number): number { return 123; } other() { return 456; } } }'),
    'tsx': ('sample.tsx', 'Item', 'export const Item = () => <div>123</div>; const other = 456;'),
    'go': ('sample.go', 'Service.Run',
        'package api\ntype Service[T any] struct{}\nfunc (s *Service[T]) Run() int { return 123 }; func Other() int { return 456 }'),
    'rust': ('sample.rs', 'api.Service.run',
        'mod api { impl<T> Service<T> { fn run(&self) -> i32 { 123 } fn other(&self) -> i32 { 456 } } }'),
    'java': ('Service.java', 'Service.run',
        'class Service { int run() { return 123; } int other() { return 456; } }'),
    'c': ('sample.c', 'run', 'int *run(void) { return (int *)123; } int other(void) { return 456; }'),
    'cpp': ('sample.cpp', 'api.Service.run',
        'namespace api { class Service { int run() { return 123; } int other() { return 456; } }; }'),
    'csharp': ('Service.cs', 'Api.Service.Run',
        'namespace Api; class Service { public int Run() => 123; public int Other() => 456; }'),
    'kotlin': ('Service.kt', 'Service.run',
        'class Service {\n fun run(): Int { return 123 }\n fun other(): Int = 456\n}\n'),
    'swift': ('Service.swift', 'Service.run',
        'struct Service { func run() -> Int { return 123 }; func other() -> Int { return 456 } }'),
    'ruby': ('sample.rb', 'Api.Service.run',
        'module Api; class Service; def run; 123; end; def other; 456; end; end; end'),
    'php': ('sample.php', 'Api.Service.run',
        '<?php namespace Api; class Service { function run() { return 123; } function other() { return 456; } }'),
    'lua': ('sample.lua', 'Service.run',
        'function Service.run() return 123 end\nfunction Service.other() return 456 end'),
    'bash': ('sample.sh', 'run', 'run() { printf 123; }; other() { printf 456; }'),
}


SWIFT_CONDITIONAL = '''// 中文 😀
enum Action {
    case buy, sell
    #if canImport(SwiftUI)
    var color: Int {
        switch self {
        case .buy: return 1
        case .sell: return 2
        }
    }
    #endif
}
struct Service { func run() -> Int { return 123 }; func other() -> Int { return 456 } }
'''


class ParserAvailabilityTests(unittest.TestCase):
    def test_missing_parser_has_actionable_message_without_fallback(self):
        with patch.dict('sys.modules', {'tree_sitter': None}):
            with self.assertRaisesRegex(ValueError, r'Go parser unavailable.*auto-monitor\[languages\]'):
                function_languages.parser('go')
