"""Real loop and Git regression checks for bounded module handoff."""
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.git_history import GitHistory
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import file_snapshot, snapshot_fingerprint, workspace_fingerprint
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


class ModuleHandoffTests(unittest.TestCase):


    def test_new_boundary_snapshot_detects_same_size_rewrite_mode_delete_and_symlink(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root/'source.py'; source.write_text('first')
            (root/'a').mkdir(); (root/'a/file.py').write_text('nested')
            (root/'a.py').write_text('sibling with shared prefix')
            link = root/'link'; link.symlink_to('source.py')
            previous = None
            changes = [lambda: None, lambda: source.write_text('other'), lambda: source.chmod(0o700),
                       lambda: link.unlink(), lambda: source.unlink()]
            for change in changes:
                change()
                snapshot = file_snapshot(root)
                tree = snapshot_fingerprint(root, snapshot)
                self.assertEqual(tree, workspace_fingerprint(root))
                self.assertNotEqual(tree, previous)
                previous = tree

    def test_unreadable_snapshot_cannot_be_used_as_a_valid_fingerprint(self):
        with self.assertRaises(PermissionError):
            snapshot_fingerprint(Path('/project'), {'/project/private.py': 'unreadable'})

    def test_large_git_snapshot_uses_one_literal_index_update_and_preserves_real_index(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); project=root/'project'; project.mkdir(); run=root/'run'; run.mkdir()
            def git(*args):
                return subprocess.check_output(['git', '-C', str(project), *args])
            git('init', '-q')
            (project/'staged.txt').write_text('staged')
            git('add', 'staged.txt')
            (project/'staged.txt').write_text('unstaged')
            names = [f'part-{i}.py' for i in range(600)] + ['space name', 'line\nbreak', ':(exclude)literal']
            for name in names:(project/name).write_text('source')
            (project/'.gitignore').write_text('ignored.bin\n')
            (project/'ignored.bin').write_text('generated evidence')
            index_before=git('ls-files', '--stage', '-z')
            calls=[]
            original=GitHistory.git
            def call(history, *args, **kwargs):
                calls.append(args)
                return original(history,*args,**kwargs)
            # Git handles content hashing; Python must not pre-read all content too.
            with patch.object(GitHistory,'git',call), patch('auto_monitor.workspace._file_token',side_effect=AssertionError('duplicate content read')):
                history=GitHistory.open(project,run,'required')
            self.assertEqual(len([a for a in calls if a==('update-index','--add','-z','--stdin')]),1)
            self.assertEqual(index_before,git('ls-files','--stage','-z'))
            paths=set(git('ls-tree','-r','--name-only','-z',history.initial).decode().split('\0'))
            self.assertTrue(set(names)<=paths)
            self.assertNotIn('ignored.bin',paths)
            self.assertEqual(git('show',history.initial+':staged.txt'),b'unstaged')
            (project/names[0]).unlink()
            changed=history.begin_round(1)
            self.assertNotIn(names[0],git('ls-tree','-r','--name-only','-z',changed).decode().split('\0'))
            self.assertEqual(index_before,git('ls-files','--stage','-z'))

class AuditScopeTests(unittest.TestCase):
    def test_future_module_findings_keep_ids_and_do_not_block_current_module(self):
        from auto_monitor.audit import AuditLedger
        audit=AuditLedger()
        audit.update(['M1／missing check','M2/summary missing','M3:detail missing'],[],1,'tree',['M1'],
                     lambda _: [],known_modules={'M1','M2','M3'})
        self.assertEqual([i['module_ids'] for i in audit.items],[['M1'],['M2'],['M3']])
        audit.update([], [{'id':'AUD-1','summary':'Fix verified','evidence':['app.py']}],2,'new',['M1'],
                     lambda _: [],known_modules={'M1','M2','M3'})
        self.assertEqual(audit.pending({'M1'}),[])
        self.assertEqual([i['id'] for i in audit.pending()],['AUD-2','AUD-3'])
        # Repeated findings retain their existing IDs, not duplicate issues.
        reported,_=audit.update(['M2/summary missing'],[],3,'same',['M1'],lambda _: [],known_modules={'M1','M2','M3'})
        self.assertEqual(reported,['AUD-2'])

    def test_legacy_scope_repair_retains_states_and_ambiguous_or_unknown_ownership(self):
        from auto_monitor.audit import AuditLedger
        audit=AuditLedger()
        audit.record(['M2／future page missing','M9/unknown','Shared issue mentions M2 elsewhere'],1,['M1'])
        before=[(i['id'],i['summary'],i['status']) for i in audit.items]
        changes=audit.reconcile_modules({'M1','M2'})
        self.assertEqual(changes,[{'id':'AUD-1','before':['M1'],'after':['M2']}])
        self.assertEqual(before,[(i['id'],i['summary'],i['status']) for i in audit.items])
        self.assertEqual([i['module_ids'] for i in audit.items],[['M2'],['M1'],['M1']])
        self.assertEqual(audit.reconcile_modules({'M1','M2'}),[])
