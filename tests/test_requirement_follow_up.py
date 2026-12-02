"""Committed requirement acceptance continues only when the request asks for another requirement."""
import json
import re
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from auto_monitor.requirements_review import requests_follow_up
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


FOLLOW = '实现当前需求。reviewer 审核通过并由 watcher 提交后，继续下一轮功能需求补充。'
NEXT = {**BRIEF, 'summary': 'Next capability found',
        'refined_requirement': 'Add a boundary check in app.py for empty input and reject it.',
        'acceptance_criteria': ['empty input is rejected', 'existing accepted behavior stays']}


def _git(root, *args):
    return subprocess.check_output(['git', '-C', str(root), *args], text=True).strip()


class CitingReviewer(ScriptedProvider):
    def __init__(self, scripts, root):
        super().__init__('reviewer', scripts)
        self.root = root

    def _command(self, session, prompt_file, read_only):
        prompt = prompt_file.read_text(encoding='utf-8')
        match = re.search(r'Worker checkpoint: ([0-9a-f]{40,64})', prompt)
        script = self.scripts[0] if self.scripts else {}
        if match and script.get('cite') and isinstance(script.get('verdict'), dict):
            verdict = script['verdict']
            verdict['evidence'] = ['app.py', match.group(1)]
            for item in verdict.get('issue_resolutions') or []:
                item['evidence'] = ['app.py', match.group(1)]
        return super()._command(session, prompt_file, read_only)


class RequirementFollowUpTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        subprocess.run(['git', '-C', str(self.root), 'checkout', '-q', '-b', 'main'], check=True)
        subprocess.run(['git', '-C', str(self.root), 'config', 'user.email', 'test@local'], check=True)
        subprocess.run(['git', '-C', str(self.root), 'config', 'user.name', 'Fixture'], check=True)
        (self.root / 'app.py').write_text('print("base")\n', encoding='utf-8')
        subprocess.run(['git', '-C', str(self.root), 'add', 'app.py'], check=True)
        subprocess.run(['git', '-C', str(self.root), 'commit', '-qm', 'base'], check=True)
        self.base = _git(self.root, 'rev-parse', 'HEAD')

    def tearDown(self):
        self.temp.cleanup()

    def loop(self, worker, reviewer, requirement=FOLLOW, checks=None, **kwargs):
        return Supervisor(RunConfig(
            requirement, self.root, worker, reviewer=reviewer, workflow='review-first',
            run_dir=self.root / 'run', git_history='required', retry_delay_s=0,
            checks=['test -f app.py'] if checks is None else checks,
            acceptance='reviewer gives the requirement and watcher commits',
            **kwargs,
        ), log=lambda _message: None).run()

    def done(self, touch=None, cite=False):
        script = {'verdict': _verdict('done', evidence=['app.py'])}
        if touch:
            script['touch'] = touch
        if cite:
            script['cite'] = True
        return script


    def test_negated_follow_up_does_not_authorize_another_requirement(self):
        for request in (
            '当前需求完成后，不要继续下一轮功能需求补充。',
            '不需要下一轮需求补充，实现当前功能后退出。',
            '禁止继续下一轮功能需求补充。',
            'Do not continue with another requirement.',
            "Don't continue with the next requirement.",
            'Implement this; never continue with another requirement.',
        ):
            with self.subTest(request=request):
                self.assertFalse(requests_follow_up(request))
        for request in (FOLLOW, 'Continue with another requirement.',
                        '完成需求，不要删除现有数据。继续下一轮需求补充。'):
            with self.subTest(request=request):
                self.assertTrue(requests_follow_up(request))


if __name__ == '__main__':
    unittest.main()
