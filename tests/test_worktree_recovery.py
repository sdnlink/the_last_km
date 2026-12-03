"""Missing worktree registrations retain commits, index blobs and live peers."""
import json
import shutil
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.project_workspace import git
from auto_monitor.worktree_recovery import archive_missing
from tests import test_project_workspace as fixtures


class WorktreeRecoveryTests(unittest.TestCase):
    setUp=fixtures.ProjectWorkspaceTests.setUp
    workspace=fixtures.ProjectWorkspaceTests.workspace
    def stale(self, name='missing'):
        parent=self.root/name
        checkout=parent/'nested'/'checkout'
        git(self.source,'worktree','add','--detach',str(checkout))
        (checkout/'staged.txt').write_text('uncommitted staged content\n')
        git(checkout,'add','staged.txt')
        common=self.source/'.git'
        metadata=Path((checkout/'.git').read_text().strip()[8:])
        shutil.rmtree(parent)
        return common,metadata,checkout

    def test_archive_pins_history_and_index_and_keeps_original_metadata(self):
        live=self.root/'live';git(self.source,'worktree','add','-b','live',str(live))
        common,metadata,checkout=self.stale()
        before={str(p.relative_to(metadata)):p.read_bytes() for p in metadata.rglob('*') if p.is_file()}
        (live/'app.py').write_text('live draft\n')
        receipts=archive_missing(self.source,common)
        self.assertEqual(len(receipts),1)
        receipt=receipts[0]
        self.assertEqual(receipt['worktree'],str(checkout))
        self.assertEqual(receipt['status'],'archived')
        archive=next((common/'auto-moniter-worktree-archives').iterdir())
        saved=archive/'metadata'
        self.assertEqual(before,{str(p.relative_to(saved)):p.read_bytes() for p in saved.rglob('*') if p.is_file()})
        self.assertFalse(metadata.exists())
        self.assertEqual(git(self.source,'show',receipt['index_commit']+':staged.txt'),'uncommitted staged content')
        self.assertTrue(receipt['refs'])
        for ref in receipt['refs']:self.assertTrue(git(self.source,'rev-parse','--verify',ref))
        self.assertEqual(json.loads((archive/'receipt.json').read_text()),receipt)
        self.assertEqual((live/'app.py').read_text(),'live draft\n')
        self.assertEqual(git(live,'symbolic-ref','HEAD'),'refs/heads/live')
        self.assertEqual(archive_missing(self.source,common),[])

    def test_locked_missing_worktree_and_existing_checkout_are_not_archived(self):
        common,metadata,_=self.stale()
        (metadata/'locked').write_text('offline checkout\n')
        self.assertEqual(archive_missing(self.source,common),[])
        self.assertTrue(metadata.is_dir())
        (metadata/'locked').unlink()
        # An existing empty directory is not proof that its user data is gone.
        target=Path((metadata/'gitdir').read_text().strip()).parent
        target.mkdir(parents=True)
        self.assertEqual(archive_missing(self.source,common),[])
        self.assertTrue(metadata.is_dir())

    def test_creation_archives_stale_registration_then_creates_branch(self):
        common,metadata,old=self.stale()
        workspace=self.workspace([])
        self.assertNotEqual((metadata/'gitdir').read_text().strip(),str(old/'.git'))
        self.assertEqual(git(workspace.cwd,'rev-parse','HEAD'),self.baseline)
        self.assertTrue((common/'auto-moniter-worktree-archives').is_dir())

    def test_failed_worktree_add_removes_only_its_new_unchanged_branch(self):
        def fail(cwd,*args,**options):
            if args[:2]==('worktree','add'):
                git(cwd,'update-ref','refs/heads/'+args[3],self.baseline)
                raise ValueError('simulated worktree creation failure')
            return git(cwd,*args,**options)
        with patch('auto_monitor.project_workspace.git',side_effect=fail):
            with self.assertRaisesRegex(ValueError,'creation failure'):
                self.workspace([])
        self.assertEqual(git(self.source,'for-each-ref','--format=%(refname)','refs/heads/auto-moniter-task/'),'')
        self.assertEqual(git(self.source,'rev-parse','HEAD'),self.baseline)

    def test_preexisting_branch_is_preserved_when_worktree_add_fails(self):
        branch='refs/heads/auto-moniter-task/'+f'{1:032x}'
        git(self.source,'update-ref',branch,self.baseline)
        with self.assertRaises(ValueError):self.workspace([])
        self.assertEqual(git(self.source,'rev-parse',branch),self.baseline)
