import copy
import json
import tempfile
import unittest
from pathlib import Path

from auto_monitor.acceptance_times import fill
from auto_monitor.events import record
from auto_monitor.function_tasks import FunctionTasks
from console.dispatch import page
from console.milestones import dispatch_times, milestone_events
from tests.support import task


class AcceptanceTimeTests(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory();self.addCleanup(temp.cleanup)
        self.root=Path(temp.name);self.run=self.root/'run';self.run.mkdir()
        self.state={'cwd':str(self.root),'function_tasks':{'current':None,'accepted':[
            {'task':task('F1','app.py'),'round':1,'tree':'a'*64,'evidence':[]}]}}
        self.at='2026-12-03T03:00:00+00:00'

    def test_protocol_event_remains_available_after_log_rotation(self):
        record(self.run,'protocol_assignment_accepted',task_id='F1',round=1,tree='a'*64,accepted_at=self.at)
        (self.run/'events.jsonl').unlink()
        record(self.run,'unrelated',message='later event')
        events=list(milestone_events(self.run))
        self.assertEqual(dispatch_times(events)[('accepted','F1','1')],self.at)
        self.assertEqual(fill(self.run,self.state,recorded_events=events),1)
        accepted=self.state['function_tasks']['accepted'][0]
        self.assertEqual(accepted['accepted_at'],self.at)
        self.assertEqual(accepted['accepted_at_source'],'acceptance_event')
        restored=FunctionTasks(self.state['function_tasks']).export()
        self.assertEqual(restored['accepted'][0]['accepted_at'],self.at)

    def test_saved_acceptance_time_is_displayed_without_events_and_never_replaced(self):
        accepted=self.state['function_tasks']['accepted'][0]
        accepted.update(accepted_at=self.at,accepted_at_source='recorded')
        record(self.run,'protocol_assignment_accepted',task_id='F1',round=1,accepted_at='2026-12-04T00:00:00Z')
        self.assertEqual(fill(self.run,self.state),0)
        shown=page(self.state,times={('accepted','F1','1'):'2026-12-04T00:00:00Z'})
        self.assertEqual(shown['items'][0]['at'],self.at)

    def test_matching_reviewer_report_recovers_historical_time_and_marks_its_source(self):
        directory=self.root/'.auto-monitor/history/task';directory.mkdir(parents=True)
        self.state['git_history']={'directory':str(directory)}
        report={'index':1,'role':'reviewer','task_id':'F1','tree':'a'*64,
                'task_status':'accepted','concluded_at':self.at}
        (directory/'001-reviewer.json').write_text(json.dumps({'result':report}))
        self.assertEqual(fill(self.run,self.state),1)
        accepted=self.state['function_tasks']['accepted'][0]
        self.assertEqual(accepted['accepted_at'],self.at)
        self.assertEqual(accepted['accepted_at_source'],'reviewer_report')

    def test_missing_or_wrong_version_evidence_does_not_get_a_fabricated_time(self):
        self.state['rounds']=[{'index':1,'role':'reviewer','task_id':'F1','tree':'b'*64,
                              'task_status':'accepted','concluded_at':self.at}]
        events=[{'event':'protocol_assignment_accepted','task_id':'F1','round':'1','tree':'b'*64,'at':self.at},
                {'event':'function_accepted','task_id':'OTHER','round':'1','at':self.at}]
        self.assertEqual(fill(self.run,self.state,recorded_events=events),0)
        self.assertNotIn('accepted_at',self.state['function_tasks']['accepted'][0])

    def test_finished_snapshot_round_count_does_not_hide_task_actions(self):
        self.state['rounds']=4
        self.assertEqual(fill(self.run,self.state,recorded_events=[]),0)
        self.assertNotIn('accepted_at',self.state['function_tasks']['accepted'][0])

    def test_legacy_and_protocol_round_types_are_normalized_without_retiming_duplicates(self):
        events=[{'event':'function_accepted','task_id':'F1','round':1,'at':self.at},
                {'event':'protocol_assignment_accepted','task_id':'F1','round':'1','at':'2026-12-04T00:00:00Z'}]
        self.assertEqual(dispatch_times(events)[('accepted','F1','1')],self.at)

    def test_invalid_timestamp_fields_are_rejected_and_legacy_rows_remain_valid(self):
        FunctionTasks(self.state['function_tasks'])
        for changes in [{'accepted_at':'tomorrow'},{'accepted_at':self.at,'accepted_at_source':[]},
                        {'accepted_at_source':'recorded'},{'accepted_at':'2026-12-03T03:00:00'}]:
            value=copy.deepcopy(self.state['function_tasks']);value['accepted'][0].update(changes)
            with self.subTest(changes=changes),self.assertRaises(ValueError):FunctionTasks(value)
