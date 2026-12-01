import json
import unittest

from auto_monitor.verdict import parse_verdict


class VerdictTests(unittest.TestCase):
    def test_plan_change_reports_the_git_tree_used_as_a_plan_revision(self):
        from tests.test_supervisor import _verdict

        proposal = {'kind': 'evidence_gap', 'base_revision': 'a' * 40, 'summary': '补采观察',
                    'criterion_id': 'req:1:1', 'source_id': 'original', 'quote': '',
                    'affected_task_ids': ['FINAL'], 'assignment': None, 'prerequisite_id': '',
                    'observed': '缺少观察', 'expected': '取得观察', 'evidence_log': ''}
        payload = {**_verdict('continue'), 'task_id': 'FINAL', 'task_status': 'changes_required',
                   'next_task': None, 'plan_changes': [proposal]}
        verdict = parse_verdict(json.dumps(payload), function_gate=True)
        self.assertIn('base_revision', verdict.parse_error)
        self.assertIn('64 位摘要', verdict.parse_error)
        self.assertEqual(verdict.plan_changes, [])
        payload['plan_changes'][0]['base_revision'] = 'b' * 64
        valid = parse_verdict(json.dumps(payload), function_gate=True)
        self.assertEqual(valid.parse_error, '')
        self.assertEqual(valid.plan_changes, [payload['plan_changes'][0]])

    def test_malformed_plan_change_diagnostics_do_not_raise_or_accept_the_proposal(self):
        from tests.test_supervisor import _verdict

        for invalid in (None, {}, ['invalid'], [{}], [{'base_revision': []}]):
            verdict = parse_verdict(json.dumps({**_verdict('continue'), 'plan_changes': invalid}), function_gate=True)
            self.assertIn('plan_changes', verdict.parse_error)
            self.assertEqual(verdict.plan_changes, [])

    def test_completion_requires_explicit_valid_scope(self) -> None:
        from tests.test_supervisor import _verdict

        for scope in (None, "", "unknown", "module", "requirement"):
            payload = _verdict("done")
            if scope is None:
                payload.pop("scope")
            else:
                payload["scope"] = scope
            verdict = parse_verdict(json.dumps(payload))
            self.assertEqual(verdict.status, "done" if scope in {"module", "requirement"} else "continue")
            if verdict.status == "done":
                self.assertEqual(verdict.scope, scope)

    def test_parses_fenced_json(self) -> None:
        text = """I finished the handler.

```json
{"status":"continue","summary":"route exists","done":["route"],"gaps":["tests"],"next_actions":["add tests"],"evidence":["app.py"],"blockers":[]}
```
"""
        verdict = parse_verdict(text)
        self.assertEqual(verdict.status, "continue")
        self.assertEqual(verdict.gaps, ["tests"])

    def test_done_with_gaps_is_continue(self) -> None:
        raw = json.dumps(
            {
                "status": "done",
                "summary": "mostly",
                "done": ["ui"],
                "gaps": ["error state"],
                "next_actions": [],
                "evidence": ["app.py"],
                "blockers": [],
            }
        )
        self.assertEqual(parse_verdict(raw).status, "continue")

    def test_last_conclusion_wins(self) -> None:
        early = json.dumps(
            {
                "status": "done",
                "summary": "draft",
                "done": [],
                "gaps": [],
                "next_actions": [],
                "evidence": ["old"],
                "blockers": [],
            }
        )
        final = json.dumps(
            {
                "status": "continue",
                "summary": "real",
                "done": [],
                "gaps": ["missing tests"],
                "next_actions": ["add tests"],
                "evidence": ["new"],
                "blockers": [],
            }
        )
        verdict = parse_verdict(early + "\ntool output\n" + final)
        self.assertEqual(verdict.summary, "real")
        self.assertEqual(verdict.gaps, ["missing tests"])

    def test_blocked_without_blocker_continues(self) -> None:
        raw = json.dumps(
            {
                "status": "blocked",
                "summary": "stuck",
                "done": [],
                "gaps": [],
                "next_actions": [],
                "evidence": [],
                "blockers": [],
            }
        )
        verdict = parse_verdict(raw)
        self.assertEqual(verdict.status, "continue")
        self.assertTrue(verdict.gaps)

    def test_empty_output_continues(self) -> None:
        verdict = parse_verdict("  ")
        self.assertEqual(verdict.status, "continue")
        self.assertTrue(verdict.gaps)

    def test_unstructured_output_continues(self) -> None:
        verdict = parse_verdict("All done, ship it.")
        self.assertEqual(verdict.status, "continue")
        self.assertTrue(verdict.parse_error)


if __name__ == "__main__":
    unittest.main()
