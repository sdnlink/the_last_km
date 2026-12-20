"""Committed requirement acceptance continues only when the request asks for another requirement."""
import unittest

from auto_monitor.requirements_review import requests_follow_up


FOLLOW = '实现当前需求。reviewer 审核通过并由 watcher 提交后，继续下一轮功能需求补充。'
class RequirementFollowUpTests(unittest.TestCase):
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
