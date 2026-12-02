import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.audit import AuditLedger
from auto_monitor.modules import ModuleLedger
from auto_monitor.providers import PreparedCommand
from auto_monitor.runtime_policy import RetryWatch, reserve_seconds
from auto_monitor.supervisor import Supervisor
from auto_monitor.verdict import Verdict
from tests.support import ScriptedProvider, _verdict
from tests.support import BRIEF

TREE='a'*64
PLAN=[{'id':key,'title':key,'acceptance':['works']} for key in ['Web','Native']]

class ScopeAndHistoryTests(unittest.TestCase):
    def test_review_scopes_preserve_independent_acceptance_but_shared_changes_revalidate(self):
        m=ModuleLedger(PLAN)
        for key,paths in [('Web',['preview/**','shared/**']),('Native',['Sources/**','shared/**'])]:
            m.review_scope(key,paths);m.items[key].update(status='accepted',tree=TREE)
        m=ModuleLedger.restore(m.export())
        self.assertEqual(m.invalidate('b'*64,['Sources/app.swift']),['Native'])
        self.assertEqual(m.items['Web']['status'],'accepted')
        self.assertEqual(m.invalidate('c'*64,['shared/config.json']),['Web'])
        self.assertTrue(m.items['Web']['evidence']==[])

    def test_changes_require_revalidation_without_erasing_last_closure(self):
        a=AuditLedger();a.record(['Web/empty input fails'],1,['Web'])
        resolution={'id':'AUD-1','summary':'Fixed input','evidence':['preview/index.html']}
        a.resolve([resolution],2,TREE,lambda _:[])
        old=a.items[0]['resolution']
        self.assertEqual(a.invalidate('b'*64,{'Native'},['Sources/app.swift']),[])
        self.assertEqual(a.invalidate('c'*64,{'Web'},['preview/index.html']),['AUD-1'])
        self.assertEqual(a.pending()[0]['status'],'needs_review')
        self.assertEqual(a.pending()[0]['resolution'],old)
        a=AuditLedger.restore(a.export())
        self.assertEqual(a.invalidate('d'*64,{'Web'},['preview/index.html']),[])
        a.record(['AUD-1: reproduced empty input failure'],3,['Web'])
        self.assertEqual(a.pending()[0]['status'],'open')
        self.assertIsNone(a.pending()[0]['resolution'])


class RetryAndBudgetTests(unittest.TestCase):


    def test_retry_timer_recovers_only_after_substantive_output(self):
        watch=RetryWatch(10)
        with patch('auto_monitor.runtime_policy.time.monotonic',return_value=1):
            watch.feed(1,b'Reconnect');watch.feed(1,b'ing... 1/5\n')
        with patch('auto_monitor.runtime_policy.time.monotonic',return_value=12):
            watch.feed(0,b'{"type":"turn.started"}\n');self.assertTrue(watch.exhausted())
            watch.feed(0,b'{"type":[]}\n{"type":"item.completed","item":{"type":"error","message":"502 upstream"}}\n')
            self.assertTrue(watch.exhausted())
            watch.feed(0,b'{"type":"item.completed","item":{"type":"command_execution"}}\n')
            self.assertFalse(watch.exhausted())


    def test_format_only_acceptance_is_explicitly_incomplete(self):
        from console.acceptance import coverage_warning
        self.assertIn('不能证明功能',coverage_warning(['git diff --check']))
        self.assertEqual(coverage_warning(['node --test behavior.cjs','git diff --check']),'')
