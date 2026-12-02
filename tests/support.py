"""Subprocess providers and assignment data shared by current regression tests."""
import json
import sys
import textwrap
from pathlib import Path
from auto_monitor.providers import PreparedCommand, Provider

class ScriptedProvider(Provider):
    def __init__(self, name: str, scripts: list[dict]) -> None:
        super().__init__(name, "scripted", True)
        self.scripts = list(scripts)
        self.calls: list[dict] = []

    def start_command(self, prompt_file, cwd, schema_file, *, model="", extra_args=(), read_only=False):
        return self._command("", prompt_file, read_only)

    def resume_command(self, session_id, prompt_file, cwd, schema_file, *, model="", extra_args=(), read_only=False):
        return self._command(session_id, prompt_file, read_only)

    def _command(self, session_id: str, prompt_file: Path, read_only: bool) -> PreparedCommand:
        if not self.scripts:
            raise AssertionError(f"{self.name} has no scripted turns left")
        script = self.scripts.pop(0)
        prompt = prompt_file.read_text(encoding="utf-8")
        self.calls.append({"session_id": session_id, "prompt": prompt, "read_only": read_only})
        payload = {
            "type": "result",
            "session_id": script.get("session_id", f"{self.name}-session"),
            "status": "idle",
            "provider": self.name,
            "result": script.get("text", json.dumps(script["verdict"])),
        }
        code = script.get("exit_code", 0)
        script_path = prompt_file.with_suffix(".script.py")
        evidence = script.get("touch")
        touch_line = ""
        if evidence:
            touch_line = f"Path({str(prompt_file.parent.parent)!r}, {evidence!r}).write_text('changed\\n', encoding='utf-8')"
        script_path.write_text(
            textwrap.dedent(
                f"""
                import json, sys
                from pathlib import Path
                {touch_line}
                print(json.dumps({payload!r}))
                sys.stderr.write({script.get('stderr', '')!r})
                sys.exit({code})
                """
            ),
            encoding="utf-8",
        )
        return PreparedCommand([sys.executable, str(script_path)])


def _verdict(
    status: str,
    gaps: list[str] | None = None,
    actions: list[str] | None = None,
    evidence: list[str] | None = None,
    scope: str = "requirement",
    closed: list[str] | None = None,
) -> dict:
    return {
        "status": status,
        "scope": scope,
        "modules": [{"id": "main", "title": "Original requirement", "acceptance": ["All original behavior and checks pass"]}],
        "module_ids": ["main"],
        "summary": status,
        "done": [],
        "gaps": gaps or [],
        "next_actions": actions or [],
        "evidence": ["script"] if evidence is None else evidence,
        "blockers": ["need a secret"] if status == "blocked" else [],
        "issue_resolutions": [{"id": ident, "summary": "Independently verified the correction",
                               "evidence": evidence or ["app.py"]} for ident in closed or []],
    }


def task(ident, file, *, depends=(), scope='function'):
    return {'id':ident,'module_id':'main','file':file,'symbol':'parse_input',
            'objective':'Implement '+ident,'inputs':'Raw input','outputs':'Validated input',
            'boundaries':['Reject malformed values'],'verification':['Valid and invalid inputs produce distinct outcomes'],
            'depends_on':list(depends),'delivery_scope':scope,
            'criterion_ids':['main:1', 'req:1:2' if scope == 'requirement' else 'req:1:1'],
            'check_ids':['check:1'],'test_files':[]}


CHECK = "python3 -c 'from pathlib import Path; assert any(\"def parse_input\" in p.read_text() for p in Path(\".\").glob(\"*.py\"))'"


def verification_task(ident='VERIFY', file='app.py', *, depends=()):
    return {**task(ident,file,scope='requirement',depends=depends),
            'kind':'verification','criterion_ids':['main:1','req:1:1','req:1:2']}


class FunctionWorker(ScriptedProvider):
    def _command(self, session_id, prompt_file, read_only):
        script = self.scripts[0]
        command = super()._command(session_id, prompt_file, read_only)
        script_path = Path(command.argv[-1])
        if 'source' in script or 'writes' in script:
            writes = script['writes'] if 'writes' in script else {script.get('touch', 'app.py'):script['source']}
            append = '\nfrom pathlib import Path\n'
            for name, value in writes.items():
                path = str(prompt_file.parent.parent / name)
                append += (f'Path({path!r}).unlink()\n' if value is None
                           else f'Path({path!r}).write_text({value!r})\n')
            source = script_path.read_text().replace('sys.exit(', append + 'sys.exit(', 1)
            script_path.write_text(source)
        elif script.get('touch'):
            script_path.write_text(script_path.read_text().replace("changed\\n", "def parse_input():\\n    return 42\\n"))
        return command


def result(ident, decision, *, status='continue', file='app.py', next_task=None, gaps=()):
    from auto_monitor.pipeline_protocol import empty
    action = {'done': 'submit', 'incomplete': 'submit', 'accepted': 'accept', 'changes_required': 'revise'}[decision]
    return {'verdict': empty(action, status, evidence=[file], requests=list(gaps),
                             module_ids=['main'] if decision == 'accepted' else [])}


def plan(first):
    from auto_monitor.pipeline_protocol import empty
    return {'verdict': empty('dispatch', 'Plan the assigned behavior', plan=[first], modules=_verdict('continue')['modules'])}


def planning(first, backlog=None):
    value = plan(first)
    value['verdict']['plan'] = backlog or [first]
    return value


def final_task(ident='F1', file='app.py', **kwargs):
    value = task(ident, file, scope='requirement', **kwargs)
    value['criterion_ids'] = ['main:1', 'req:1:1', 'req:1:2']
    return value


BRIEF={'status':'ready','summary':'Requirement clarified','refined_requirement':'Implement original behavior and reject invalid inputs.',
       'acceptance_criteria':['valid input succeeds','invalid input rejected'],'constraints':['Preserve original scope'],
       'assumptions':['Use existing project conventions'],'blockers':[]}


def approve_requirement_coverage():
 return {'verdict':{},'text':json.dumps({'status':'pass','summary':'Source requirements covered','findings':[]})}



def write_planning_reviewer(binary):
    """Write a native CLI stand-in so process tests never contact a model service."""
    from auto_monitor.pipeline_protocol import empty
    assignment = final_task()
    template = empty('dispatch', 'Plan the process-control test', plan=[assignment],
                     modules=_verdict('continue')['modules'])
    binary.parent.mkdir(parents=True, exist_ok=True)
    binary.write_text('#!' + sys.executable + '\nimport json,sys\n'
        'prompt=sys.stdin.read()\n'
        'context=json.JSONDecoder().raw_decode(prompt.split("本轮结构化输入：\\n",1)[1])[0]\n'
        'value=' + repr(template) + '\n'
        'value.update(task_id=context["task_id"], candidate_id=context["candidate_id"], input_revision=context["input_revision"])\n'
        'print(json.dumps(value))\n')
    binary.chmod(0o700)
