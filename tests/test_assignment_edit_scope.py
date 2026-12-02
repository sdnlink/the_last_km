"""Atomic app changes keep explicit permissions and recover without unchanged writers."""
import json
import tempfile
import unittest
from pathlib import Path

from auto_monitor import function_gate, function_tasks
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import final_task
from tests.support import FunctionWorker, plan, result
from tests.support import BRIEF
from tests.support import ScriptedProvider

CHECK = "python3 -c \"from app import parse_input; assert parse_input() == 42\""
SOURCE = "from pathlib import Path\nimport json\ndef parse_input():\n    return load_route()\ndef load_route():\n    return json.loads(Path('routes.json').read_text())['steps']\n"
WRITES = {'app.py':SOURCE, 'routes.json':'{"steps":42}\n', 'NOTE.md':'Original climbing route.\n'}
EDITS = list(WRITES)


class AssignmentEditScopeTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory();self.addCleanup(self.temp.cleanup)
        self.root=Path(self.temp.name)
        (self.root/'app.py').write_text('def parse_input():\n    return 0\n')

    def monitor(self, worker, reviewer, **extra):
        return Supervisor(RunConfig('Implement the route and wire its resources',self.root,worker,
            reviewer=reviewer,workflow='review-first',function_dispatch=True,checks=[CHECK],
            git_history='off',run_dir=self.root/'run',max_rounds=2,retry_delay_s=0,**extra),log=lambda _:None)

    def response(self, decision, **extra):
        value=result('F1',decision,status='done' if decision in ('done','accepted') else 'continue',**extra)
        value['verdict']['evidence']=EDITS
        return value


    def test_verification_or_integration_cannot_expand_scope_through_edit_files(self):
        value={**final_task(),'kind':'verification','edit_files':['routes.json']}
        with self.assertRaisesRegex(ValueError,'verified implementation'):
            function_tasks.validate(value)


if __name__=='__main__':unittest.main()
