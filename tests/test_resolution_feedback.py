"""issue_resolutions schema and specific validation feedback for agents."""
import json
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

from auto_monitor.audit import resolutions
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import ScriptedProvider, _verdict


def _base(**extra):
    data = {
        "status": "done",
        "scope": "module",
        "module_ids": ["CYCLE-1"],
        "modules": [{"id": "CYCLE-1", "title": "m", "acceptance": ["a"], "depends_on": []}],
        "summary": "close issues",
        "done": ["item"],
        "gaps": [],
        "next_actions": [],
        "evidence": ["app.py"],
        "blockers": [],
        "issue_resolutions": [],
    }
    data.update(extra)
    return data


def _closure(ident="AUD-1", summary="Verified the fix independently", evidence=None):
    return {"id": ident, "summary": summary,
            "evidence": ["app.py"] if evidence is None else evidence}


def _section(prompt: str, heading: str) -> str:
    """Extract text under a prompt heading until the next blank-line-separated title-like line."""
    marker = heading
    start = prompt.find(marker)
    if start < 0:
        return ""
    rest = prompt[start + len(marker):]
    # Stop before the fixed instructions block so template text cannot satisfy assertions.
    for stop in ("\nWhen this turn ends,", "\nField rules:", "\nWorkspace snapshot:",
                 "\nAccepted module milestones:", "\nOpen audit issues"):
        at = rest.find(stop)
        if at >= 0:
            rest = rest[:at]
            break
    return rest


class ResolutionSchemaTests(unittest.TestCase):


    def test_audit_resolutions_helper_still_enforces_one_to_four(self):
        with self.assertRaisesRegex(ValueError, "1-4 evidence strings"):
            resolutions([_closure(evidence=[f"f{i}.py" for i in range(5)])])
        with self.assertRaisesRegex(ValueError, "1-4 evidence strings"):
            resolutions([_closure(evidence=[])])
        ok = resolutions([_closure(evidence=["a.py", "b.py", "c.py", "d.py"])])
        self.assertEqual(len(ok[0]["evidence"]), 4)
