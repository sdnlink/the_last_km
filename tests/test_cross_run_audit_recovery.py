"""Cross-run references and invalid closures cannot force implementation retries."""
import json
import tempfile
import unittest
from pathlib import Path

from auto_monitor.audit import AuditLedger
from auto_monitor.supervisor import Supervisor, RunConfig
from tests.support import ScriptedProvider, _verdict
from tests.support import BRIEF


class CrossRunAuditTests(unittest.TestCase):
    def test_foreign_findings_keep_provenance_and_cannot_alias_newly_allocated_ids(self):
        a=AuditLedger()
        original=['M/first problem','AUD-1: M/second inherited problem','AUD-6: M/third problem']
        findings,refs=a.local_findings(original)
        ids=a.record(findings,1,['M'],known_modules={'M'})
        self.assertEqual(ids,['AUD-1','AUD-2','AUD-3'])
        self.assertEqual([r['source_id'] for r in refs],['AUD-1','AUD-6'])
        self.assertIn('second inherited problem',a.items[1]['summary'])
        self.assertIn('external audit reference: AUD-1',a.items[1]['summary'])
        self.assertEqual(a.items[1]['module_ids'],['M'])
        # An unknown closure is never translated into permission to close local IDs.
        with self.assertRaisesRegex(ValueError,'Unknown audit issue AUD-6'):
            a.resolve([{'id':'AUD-6','summary':'fixed','evidence':['app.py']}],2,'a'*64,lambda _:[])
        self.assertEqual(len(a.pending()),3)

    def run_monitor(self,root,worker,reviewer,**extra):
        return Supervisor(RunConfig('implement task',root,worker,reviewer=reviewer,
            workflow='review-first',git_history='off',run_dir=root/'run',max_rounds=1,
            review_every=1,retry_delay_s=0,**extra),log=lambda _:None).run()

    def brief(self):return {'verdict':{},'text':json.dumps(BRIEF)}
