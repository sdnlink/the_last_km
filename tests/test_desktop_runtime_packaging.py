"""Protect ELF layout when rebasing a private desktop runtime."""
import importlib.util
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location(
    'desktop_runtime_pack', Path(__file__).resolve().parents[1] / 'tools/package-desktop-runtime.py')
PACK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PACK)


class RuntimeRelocationTests(unittest.TestCase):
    def test_longer_prefix_preserves_offsets_and_adjacent_bytes(self):
        data = b'\x7fELF\0/old/lib\0' + b'\0' * 30 + b'SYMBOL'
        output = PACK.binary_prefix(data, b'/old', b'/a longer application path')
        self.assertEqual(len(output), len(data))
        self.assertIn(b'/a longer application path/lib\0', output)
        self.assertTrue(output.endswith(b'SYMBOL'))

    def test_multiple_prefixes_in_one_search_path(self):
        data = b'/old/lib:/old/plugins\0' + b'\0' * 40 + b'NEXT'
        output = PACK.binary_prefix(data, b'/old', b'/newer')
        self.assertIn(b'/newer/lib:/newer/plugins\0', output)
        self.assertEqual(len(output), len(data))
        self.assertTrue(output.endswith(b'NEXT'))

    def test_no_padding_rejects_overwriting_the_next_symbol(self):
        with self.assertRaisesRegex(ValueError, 'padding'):
            PACK.binary_prefix(b'/old/lib\0NEXT', b'/old', b'/a longer path')

    def test_unrelated_data_is_preserved(self):
        data = b'\x7fELF\0unrelated\x01\x02\x03'
        self.assertEqual(PACK.binary_prefix(data, b'/old', b'/new'), data)
