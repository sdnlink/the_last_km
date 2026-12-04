import copy
import unittest

from console.business_progress import project


class BusinessProgressTests(unittest.TestCase):
    def state(self):
        task={'id':'CREATE','objective':'创建并恢复任务'}
        return {'function_tasks':{'accepted':[{'task':task,'round':2,'tree':'bound','evidence':['real output'],
            'accepted_at':'2026-12-04T00:00:00Z'}]},'function_plan':{'tasks':[{'id':'UPLOAD','objective':'追加附件需求'}]},
            'rounds':[{'index':2,'tree':'bound','watcher_result':{'protocol':{'task_id':'CREATE',
            'execution_results':[{'check_id':'lifecycle','status':'passed','exit_code':0,'artifacts':['real.log']}]}},
            'git_checkpoint':{'business_commit':{'commit':'abc123'}}}]}

    def test_available_delivery_requires_accepted_version_commit_and_passed_operation(self):
        state=self.state()
        rows=project(state)
        self.assertEqual([row['status'] for row in rows],['available','unimplemented'])
        self.assertEqual(rows[0]['commits'],['abc123'])
        self.assertEqual(rows[0]['checks'][0]['check_id'],'lifecycle')
        for change in ('no-commit','failed','other-version','no-acceptance'):
            with self.subTest(change=change):
                value=copy.deepcopy(state)
                if change=='no-commit':value['rounds'][0]['git_checkpoint']={}
                elif change=='failed':value['rounds'][0]['watcher_result']['protocol']['execution_results'][0].update(status='failed',exit_code=1)
                elif change=='other-version':value['rounds'][0]['tree']='unrelated'
                else:value['function_tasks']['accepted']=[];value['function_plan']['tasks'].insert(0,{'id':'CREATE','objective':'创建并恢复任务'})
                self.assertEqual(project(value)[0]['status'],'partial')

    def test_calls_and_document_count_never_increase_business_completion(self):
        state=self.state();before=project(state)
        state.update(agent_calls=999,documents=200,round_count=100)
        self.assertEqual(project(state),before)

    def test_finished_report_with_numeric_round_count_uses_saved_records(self):
        state=self.state();expected=project(state)
        state['records']=state['rounds'];state['rounds']=37
        self.assertEqual(project(state),expected)

    def test_mixed_or_missing_required_checks_cannot_show_available(self):
        for case in ('failed','blocked','missing'):
            with self.subTest(case=case):
                state=self.state()
                state['function_tasks']['accepted'][0]['task']['check_ids']=['lifecycle','recovery']
                if case!='missing':
                    state['rounds'][0]['watcher_result']['protocol']['execution_results'].append(
                        {'check_id':'recovery','status':case,'exit_code':1 if case=='failed' else None})
                self.assertEqual(project(state)[0]['status'],'partial')

    def test_new_command_failure_supersedes_old_success_in_same_check(self):
        state=self.state()
        checks=state['rounds'][0]['watcher_result']['protocol']['execution_results']
        checks[0]['command']='old command'
        checks.append({'check_id':'lifecycle','command':'new command','status':'failed','exit_code':1})
        row=project(state)[0]
        self.assertEqual(row['status'],'partial')
        self.assertEqual(len(row['checks']),1)
