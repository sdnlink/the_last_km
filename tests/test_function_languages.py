"""Offline availability checks for optional native grammars."""
import unittest
from unittest.mock import patch

from auto_monitor import function_languages


class ParserAvailabilityTests(unittest.TestCase):
    def test_missing_parser_has_actionable_message_without_fallback(self):
        with patch.dict('sys.modules', {'tree_sitter': None}):
            with self.assertRaisesRegex(ValueError, r'Go parser unavailable.*auto-monitor\[languages\]'):
                function_languages.parser('go')
