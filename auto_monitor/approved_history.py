"""Stage immutable review trees; create commits only after joint acceptance."""
import json
from pathlib import Path
from auto_monitor.paths import PROJECT_STATE_EXCLUDES, history_directory
from auto_monitor.git_history import GitHistory, GitHistoryError
from auto_monitor.business_recovery import BusinessHeadChanged, validate_change


class ApprovedHistory(GitHistory):
    def __init__(self,cwd,run_dir):
        import hashlib,os
        self.cwd,self.run_dir=cwd.resolve(),run_dir.resolve()
        self.key=hashlib.sha256(os.fsencode(self.run_dir)).hexdigest()[:20]
        self.ref='refs/auto-moniter/'+self.key
        self.directory=history_directory(self.cwd, self.key)
        self.state_path=self.run_dir/'git-history.json'
        self.root=Path(self.git('rev-parse','--show-toplevel').decode().strip()).resolve()
        for p in (self.directory.parent.parent, self.directory.parent, self.directory):
            if p.is_symlink():raise GitHistoryError('History directory cannot be a symlink')
        self.directory.mkdir(parents=True,exist_ok=True)
        self.head=self.initial='';self.last_worker={};self.last_record={};self.candidate={}
        self.business_head=self._business_identity()
        self.last_reviewed={}
        self.business_commits=True
        self.last_business_commit={}
        self.audit_initial=''
        self.work_ref=''
        self.work_head=''
        self.business_updates=[]
        self.business_update_count=0
        from auto_monitor.work_checkpoint import recover as recover_work
        recover_work(self)
        if self.state_path.exists():
            saved=json.loads(self.state_path.read_text(encoding='utf-8'))
            if not saved.get('approval_only') or saved.get('project')!=str(self.cwd) or saved.get('ref') not in (self.ref, 'refs/heads/auto-moniter/'+self.key):
                raise GitHistoryError('Saved Git policy does not match review-first workflow')
            self.ref=saved['ref']
            from auto_monitor.publication import recover
            recover(self)
            saved=json.loads(self.state_path.read_text(encoding='utf-8'))
            self.head,self.initial=saved['head'],saved['initial']
            self.last_worker,self.last_record=saved.get('last_worker',{}),saved.get('last_record',{})
            self.candidate=saved.get('candidate',{})
            self.last_reviewed=saved.get('last_reviewed',{})
            self.business_head=saved.get('business_head',self.business_head)
            self.business_commits=saved.get('business_commits',False)
            self.last_business_commit=saved.get('last_business_commit',{})
            self.audit_initial=saved.get('audit_initial','')
            self.work_ref=saved.get('work_ref','')
            self.work_head=saved.get('work_head','')
            self.business_updates=saved.get('business_updates',[])
            self.business_update_count=saved.get('business_update_count',0)
            if (type(self.business_update_count) is not int or self.business_update_count < 0
                    or not isinstance(self.business_updates,list) or len(self.business_updates)>20
                    or self.business_update_count < len(self.business_updates)
                    or any(not isinstance(change,dict) or not isinstance(change.get('before'),dict)
                           or not isinstance(change.get('after'),dict) for change in self.business_updates)):
                raise GitHistoryError('Invalid saved business input changes')
            self.verify(allow_business_change=self.business_commits)
        else:
            if not self.business_head['ref'].startswith('refs/heads/') or self.business_head['ref'].startswith('refs/heads/auto-moniter/'):
                raise GitHistoryError('Start review-first on the business branch that should receive approved code')
            if self.git('rev-parse','--verify',self.ref,check=False):
                raise GitHistoryError('Existing branch has no run checkpoint')
            self.initial=self._tree()
            self.work_ref='refs/auto-moniter-work/'+self.key
            if self.git('rev-parse','--verify',self.work_ref,check=False):
                raise GitHistoryError('Existing task work ref has no checkpoint')
            self.work_head=self.git('commit-tree',self.initial,
                *(['-p',self.business_head['commit']] if self.business_head['commit'] else []),
                data=b'Unpublished task input\n').decode().strip()
            from auto_monitor.work_checkpoint import persist
            persist(self, '')

    def verify(self, *, allow_business_change=False, actual_business=None):
        actual = self._business_identity() if actual_business is None else actual_business
        if actual!=self.business_head:
            if not allow_business_change:
                raise BusinessHeadChanged('Business HEAD changed outside watcher approval; current input must be revalidated')
            validate_change(self.git, self.business_head, actual)
        if self.work_ref and self.git('rev-parse','--verify',self.work_ref,check=False).decode().strip()!=self.work_head:
            raise GitHistoryError('Task work ref changed outside watcher')
        if getattr(self, '_defer_refs', False):
            actual = self.git('rev-parse', '--verify', self.ref, check=False).decode().strip()
            if actual != self._ref_before:
                raise GitHistoryError('Git audit ref changed during publication')
            return
        if self.head:
            if self.business_commits:
                if self.git('rev-parse','--verify',self.ref).decode().strip()!=self.head:
                    raise GitHistoryError('Git audit ref changed outside watcher')
                self.git('cat-file','-e',self.initial+'^{tree}')
                return
            return super().verify()
        if self.git('rev-parse','--verify',self.ref,check=False):
            raise GitHistoryError('Unapproved branch created outside the watcher')
        if self.initial:self.git('cat-file','-e',self.initial+'^{tree}')

    def reconcile_business_head(self):
        actual=self._business_identity()
        if actual==self.business_head:
            return False
        if not self.business_commits:
            self.verify()
        self.verify(allow_business_change=True, actual_business=actual)
        if any((self.run_dir/name).exists() for name in ('publication.json','work-checkpoint.json')):
            raise GitHistoryError('Pending Git transaction must recover before adopting business HEAD')
        if self._business_identity()!=actual:
            raise BusinessHeadChanged('Business HEAD changed during reconciliation; retry from the saved checkpoint')
        from datetime import datetime,timezone
        change={'before':dict(self.business_head),'after':actual,
                'at':datetime.now(timezone.utc).isoformat()}
        self.business_head=actual
        self.candidate={}
        self.last_reviewed={}
        self.business_update_count+=1
        self.business_updates=[*self.business_updates[-19:],change]
        self._save()
        return True

    def _business_identity(self):
        return {'ref':self.git('symbolic-ref','-q','HEAD',check=False).decode().strip(),
                'commit':self.git('rev-parse','--verify','HEAD',check=False).decode().strip()}

    def begin_round(self,index):
        self.verify()
        return self._tree()

    def prepare_review(self,index,before,*,publication_paths=None,assignment_files=None,assignment_tree=None):
        self.verify()
        saved_assignment_base = self.candidate.get('assignment_base')
        self.candidate={'base':before,'commit':self._tree(),'round':index,
                        'record':str(self.run_dir/f'{index:03d}-worker-text.md'),'kind':'uncommitted_tree'}
        if self.business_commits:
            if publication_paths is not None:
                self.candidate['publication_paths'] = list(publication_paths)
            if assignment_tree is not None:
                self.candidate['assignment_base'] = self.git('rev-parse', assignment_tree+'^{tree}').decode().strip()
            self._prepare_business_tree(assignment_files, saved_assignment_base=saved_assignment_base)
            next_work=self.git('commit-tree',self.candidate['commit'],'-p',self.work_head,
                               data=f'Pending task round {index}\n'.encode()).decode().strip()
            previous=self.work_head
            self.work_head=next_work
            from auto_monitor.work_checkpoint import persist
            persist(self, previous)
        else:
            self._save()

    def _prepare_business_tree(self, assignment_files, *, saved_assignment_base=None):
        import os
        import tempfile
        from auto_monitor.publication import assignment_baseline_tree, business_tree, entries
        from auto_monitor.publication_merge import PublicationConflict

        paths = self.candidate.get('publication_paths')
        if paths and assignment_files is not None and self.business_head['commit']:
            self.candidate['assignment_base'] = assignment_baseline_tree(
                self, assignment_files, paths, saved_tree=saved_assignment_base or self.candidate.get('assignment_base'))
        for key in ('business_tree', 'publication_conflict', 'resolution_digest', 'assignment_rebased'):
            self.candidate.pop(key, None)
        try:
            with tempfile.TemporaryDirectory(prefix='auto-moniter-business-tree-') as tmp:
                self.candidate['business_tree'] = business_tree(self, Path(tmp) / 'index')
        except PublicationConflict as exc:
            self.candidate['publication_conflict'] = exc.binding
            return
        if self.candidate.get('assignment_base'):
            candidate = entries(self, self.candidate['commit'])
            preview = entries(self, self.candidate['business_tree'])
            prefix = self.cwd.relative_to(self.root)
            names = [os.fsencode(prefix / path) for path in paths]
            self.candidate['assignment_rebased'] = any(candidate.get(name) != preview.get(name) for name in names)

    def refresh_assignment_preview(self, files):
        if (not self.business_commits or not self.business_head['commit']
                or not self.candidate.get('publication_paths')
                or self.candidate.get('assignment_base') and not self.candidate.get('publication_conflict')
                or self.last_business_commit.get('round') == self.candidate['round']):
            return
        self.verify()
        old = dict(self.candidate)
        try:
            self._prepare_business_tree(files)
            self._save()
        except (OSError, ValueError, GitHistoryError):
            self.candidate = old
            raise

    def review_context(self):
        self.verify()
        candidate = self.candidate
        head = candidate['commit']
        base = self.last_reviewed.get('tree') or self.initial
        patch = self.git('diff', '--no-ext-diff', '--no-textconv', '--stat', base, head,
                         '--', '.', *PROJECT_STATE_EXCLUDES).decode(errors='replace')
        changes = self.git('diff', '--no-ext-diff', '--no-textconv', base, head,
                           '--', '.', *PROJECT_STATE_EXCLUDES).decode(errors='replace')
        from auto_monitor.runlog import clipped
        from auto_monitor.review_impact import python_impact
        impact = python_impact(self.git, base, head)
        return '\n'.join([
            'Pending immutable Git TREE snapshot, not an approved commit.',
            f'Worker checkpoint: {head}', f'Worker conclusion: {candidate["record"]}',
            f'Previous completed business review tree: {base}',
            'Inspect this delta and its affected callers, requirements and open AUDs:',
            self.diff_command(base, head),
            'Reuse unchanged verified findings from the previous business audit. '
            'Reopen them only for a changed dependency, changed evidence, failed check or concrete counterexample. '
            'Do not repeat a full audit or demand another identical test run just because the round changed.',
            'The cumulative diff remains available when shared behavior or missing scope requires it:',
            self.diff_command(self.initial, head),
            ('Business target: ' + self.business_head['ref'] + '\nExact code publication diff '
             + ('(limited to the approved assignment paths):\n' if 'publication_paths' in candidate
                else '(including initially dirty input):\n')
             + self.diff_command(self.business_head['commit'], self.candidate['business_tree'])
             if self.business_commits and self.business_head['commit'] else
             'Unborn business branch: review the complete candidate source before its first code commit.'),
            'Account for the publication diff before approval; reuse already verified unchanged portions. '
            'Describe the changes and evidence supporting your review. '

            'No file writes, tests, builds or Git commits are permitted for the reviewer.',
            *([clipped(impact, 8000)] if impact else []),
            'Delta stat:\n' + clipped(patch, 12000),
            'Use the Git command above if the delta excerpt is truncated.\nDelta:\n'
            + clipped(changes, 12000 if impact else 24000)])

    def remember_review(self, index):
        if self.candidate.get('round') == index:
            self.last_reviewed = {'round': index, 'tree': self.candidate['commit']}
            self._save()

    def _commit(self, tree, message):
        if not getattr(self, '_defer_refs', False):
            return super()._commit(tree, message)
        parents = ['-p', self.head] if self.head else []
        self.head = self.git('commit-tree', tree, *parents, data=(message+'\n').encode()).decode().strip()
        return self.head

    def _save(self):
        if not getattr(self, '_defer_refs', False):
            super()._save()

    def review_problems(self,evidence):
        if not self.candidate or not any(self.candidate['commit'] in item for item in evidence):
            return ['Review must cite the full pending worker tree snapshot hash']
        return []

    def record(self,index,role,data,*,before,raw=''):
        if not self.head:
            if self.business_commits:
                empty=self.git('hash-object','-t','tree','--stdin',data=b'').decode().strip()
                self.audit_initial=self._commit(empty,'Task audit metadata baseline')
            else:
                self._commit(self.initial,'Approved development input baseline')
                self.initial=self.head
            self._save()
        result=super().record(index,role,data,before=before,raw=raw)
        if self.business_commits:
            business=self.last_business_commit
            prefix=self.cwd.relative_to(self.root)
            result['changed_files']=[str(Path(p).relative_to(prefix)) if str(prefix)!='.' else p
                                     for p in business.get('changed_files',[])]
            result['diff_command']=self.diff_command(business.get('parent') or self.initial,business['commit'])
        return result

    def _tree(self, record=None):
        if not self.business_commits:
            return super()._tree(record)
        if record is None:
            previous=self.head
            self.head=''
            try:
                return super()._tree()
            finally:
                self.head=previous
        import tempfile
        with tempfile.TemporaryDirectory(prefix='auto-moniter-audit-index-') as tmp:
            env={'GIT_INDEX_FILE':str(Path(tmp)/'index')}
            self.git('read-tree',self.head,env=env)
            self.git('--literal-pathspecs','add','--force','--',str(record.relative_to(self.cwd)),env=env)
            return self.git('write-tree',env=env).decode().strip()

    def export(self):
        return {**super().export(),'approval_only':True,'candidate':self.candidate,'business_head':self.business_head,
                'last_reviewed':self.last_reviewed, 'business_commits':self.business_commits,
                'last_business_commit':self.last_business_commit, 'audit_initial':self.audit_initial,
                'work_ref':self.work_ref, 'work_head':self.work_head,
                'business_updates':self.business_updates,'business_update_count':self.business_update_count}
