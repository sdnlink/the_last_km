"""Project-local verified repair experience, separate from acceptance authority."""
import json
from pathlib import Path

from auto_monitor.paths import project_runs_dir


class Experience:
    def __init__(self, cwd, run):
        self.directory = project_runs_dir(Path(cwd)).parent
        self.path = self.directory/'experience.json'

    def read(self):
        if not self.path.exists() and not self.path.is_symlink():
            return {'version':1, 'lessons':[]}
        if self.path.is_symlink() or self.path.stat().st_size > 256*1024:
            raise ValueError('Unsafe project experience')
        try:
            value = json.loads(self.path.read_text(encoding='utf-8'))
        except RecursionError as exc:
            raise ValueError('Project experience is too deeply nested') from exc
        if (not isinstance(value,dict) or value.get('version') != 1
                or not isinstance(value.get('lessons'),list) or len(value['lessons']) > 64):
            raise ValueError('Invalid project experience')
        for item in value['lessons']:
            if (not isinstance(item,dict)
                    or not {'id','targets','failures','successes','observed','recovered','confirmed'} <= set(item)
                    or set(item)-{'id','targets','failures','successes','observed','recovered','confirmed','repair'}
                    or not isinstance(item['id'],str) or len(item['id']) != 64
                    or not isinstance(item['targets'],list) or len(item['targets']) > 4
                    or any(not isinstance(t,str) or len(t)>2200 for t in item['targets'])
                    or any(type(item[k]) is not int or item[k]<0 for k in ('failures','successes'))
                    or any(not isinstance(item[k],dict) for k in ('observed','recovered','confirmed'))):
                raise ValueError('Invalid project repair lesson')
            for key in ('observed','recovered','confirmed'):
                proof=item[key]
                if proof and (set(proof) != {'run','round','tree','task_id'}
                        or type(proof['round']) is not int or proof['round'] < 1
                        or any(not isinstance(proof[k],str) or not proof[k] or len(proof[k])>4096
                               for k in ('run','tree','task_id'))):
                    raise ValueError('Invalid repair experience evidence')
            repair=item.get('repair',{})
            if (not isinstance(repair,dict) or set(repair)-{'summary','evidence'}
                    or not isinstance(repair.get('summary',''),str) or len(repair.get('summary',''))>1500
                    or not isinstance(repair.get('evidence',[]),list) or len(repair.get('evidence',[]))>4
                    or any(not isinstance(v,str) or len(v)>500 for v in repair.get('evidence',[]))):
                raise ValueError('Invalid verified repair explanation')
        return value

    def summary(self):
        lessons=self.read()['lessons']
        return {'project':str(self.directory),'observed_failure_patterns':len(lessons),
                'verified_repairs':sum(item['successes'] for item in lessons),
                'verified_patterns':sum(item['successes']>0 for item in lessons),
                'changes_permissions':False,'replaces_acceptance':False,
                'lessons':[{k:item[k] for k in ('targets','failures','successes')} for item in lessons]}
