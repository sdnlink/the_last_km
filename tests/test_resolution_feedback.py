"""issue_resolutions schema and specific validation feedback for agents."""
import unittest

from auto_monitor.audit import resolutions


def _closure(ident="AUD-1", summary="Verified the fix independently", evidence=None):
    return {"id": ident, "summary": summary,
            "evidence": ["app.py"] if evidence is None else evidence}


class ResolutionSchemaTests(unittest.TestCase):


    def test_audit_resolutions_helper_still_enforces_one_to_four(self):
        with self.assertRaisesRegex(ValueError, "1-4 evidence strings"):
            resolutions([_closure(evidence=[f"f{i}.py" for i in range(5)])])
        with self.assertRaisesRegex(ValueError, "1-4 evidence strings"):
            resolutions([_closure(evidence=[])])
        ok = resolutions([_closure(evidence=["a.py", "b.py", "c.py", "d.py"])])
        self.assertEqual(len(ok[0]["evidence"]), 4)
