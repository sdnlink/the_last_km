import json
import shlex
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from auto_monitor.quality import Quality, policy
from auto_monitor.metering import UsageMeter
from auto_monitor.modules import ModuleLedger
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.providers import PreparedCommand
from auto_monitor.verdict import Verdict
from auto_monitor.workspace import file_snapshot
from tests.support import ScriptedProvider, _verdict

PLAN = _verdict('done')['modules']

class QualityPolicyTests(unittest.TestCase):


 def setUp(self):
  self.temp=tempfile.TemporaryDirectory(); self.root=Path(self.temp.name)
 def tearDown(self): self.temp.cleanup()
 def run_loop(self,worker,reviewer=None,**options):
  return Supervisor(RunConfig('task',self.root,worker,reviewer=reviewer,no_review=reviewer is None,
   git_history='off',run_dir=self.root/'run',retry_delay_s=0,modules=PLAN,**options),log=lambda _:None).run()
 def test_scoped_invalidation_propagates_dependencies_and_unknown_files_invalidate_all(self):
  plan=[{'id':'A','title':'A','acceptance':['ok'],'files':['a.py']},
        {'id':'B','title':'B','acceptance':['ok'],'files':['b.py'],'depends_on':['A']},
        {'id':'C','title':'C','acceptance':['ok'],'files':['c.py']}]
  ledger=ModuleLedger(plan)
  for m in ledger.items.values():m.update(status='accepted',tree='old')
  self.assertEqual(set(ledger.invalidate('new',['a.py'])),{'A','B'})
  self.assertEqual(ledger.items['C']['status'],'accepted');self.assertEqual(ledger.items['C']['tree'],'new')
  restored=ModuleLedger.restore(ledger.export());self.assertEqual(restored.items['C']['files'],['c.py'])
  self.assertEqual(ledger.invalidate('newer',['shared.cfg']),['C'])
 def test_meter_ignores_conclusion_claims_and_does_not_double_count_cached_tokens(self):
  meter=UsageMeter()
  output='\n'.join([json.dumps({'status':'done','tokens':100000,'cost':1}),json.dumps({'type':'turn.completed','usage':{'input_tokens':100,'cached_input_tokens':80,'output_tokens':10}})])
  meter.record(output);self.assertEqual(meter.state['tokens'],110);self.assertFalse(meter.last_cost_reported)
  meter.record(json.dumps({'type':'result','usage':{'input_tokens':5,'output_tokens':3,'cache_read_input_tokens':2},'total_cost_usd':0.2}))
  self.assertEqual(meter.state['tokens'],120);self.assertTrue(meter.exhausted({'max_cost_usd':0.1}))
 def test_files_only_reviewer_cannot_be_selected_without_strict_boundary(self):
  from auto_monitor.preflight import validate
  from auto_monitor.providers import resolve_provider
  config=RunConfig('task',self.root,resolve_provider('claude'),reviewer=resolve_provider('claude'),
                   quality_policy={'review_tools':'files_only'},review_isolation='provider')
  with self.assertRaisesRegex(ValueError,'requires strict'):validate(config)
 def test_strict_worker_mounts_original_test_files_without_blocking_new_tests(self):
  import shutil
  from auto_monitor.isolation import WorkerIsolation
  from auto_monitor.storage import write_json
  if not shutil.which('bwrap'):self.skipTest('bwrap unavailable')
  project=self.root/'project';project.mkdir();tests=project/'tests';tests.mkdir()
  test=tests/'test_api.py';test.write_text('assert False')
  run=self.root/'run';run.mkdir()
  write_json(run/'state.json',{'acceptance_baseline_paths':[str(test)]})
  boundary=WorkerIsolation(project,run)
  code="from pathlib import Path;p=Path('tests/test_api.py');Path('tests/test_new.py').write_text('new');p.write_text('weakened')"
  import subprocess
  result=subprocess.run(boundary.wrap(PreparedCommand([sys.executable,'-c',code]),'codex').argv,capture_output=True,text=True)
  self.assertNotEqual(result.returncode,0);self.assertEqual(test.read_text(),'assert False')
  self.assertTrue((tests/'test_new.py').exists());self.assertIn('Read-only file system',result.stderr)
 def test_web_quality_policy_is_normalized_and_passed_to_cli(self):
  from console.tasks import TaskStore, TaskError
  from auto_monitor.cli import build_parser
  store=TaskStore(self.root/'catalog',self.root)
  request={'title':'task','requirement':'implement API','provider':'codex','reviewer':'codex',
           'modules':PLAN,'quality_policy':{'verified_progress':True,'requirements':[{'id':'R1','text':'API','module_ids':['main'],'evidence_paths':['app.py']}]}}
  task=store.create(request);meta=store._get(task['id']);args=build_parser().parse_args(store._new_args(meta))
  self.assertEqual(args.quality_policy,Path(meta['run_dir'])/'quality-policy.json')
  self.assertEqual(task['quality_policy']['requirements'][0]['id'],'R1')
  with self.assertRaises(TaskError):store.create({**request,'reviewer':'codex','quality_policy':{'review_tools':'files_only'}})
 def test_missing_cost_is_not_treated_as_zero_and_survives_checkpoint(self):
  meter=UsageMeter();meter.record(json.dumps({'type':'turn.completed','usage':{'input_tokens':1,'output_tokens':2}}))
  restored=UsageMeter(json.loads(json.dumps(meter.state)))
  self.assertEqual(restored.state['unknown_cost_turns'],1)
  self.assertEqual(restored.state['unknown_token_turns'],0)
 def test_requirement_evidence_does_not_accept_filename_substrings(self):
  from auto_monitor.quality import cited
  self.assertFalse(cited(['app.py'],['not_app.py','other/app.py']))
  self.assertTrue(cited(['app.py'],['checked `app.py:12`']))
