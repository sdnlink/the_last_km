"""Stored role conclusion records, including historical evidence fields."""
from dataclasses import asdict, dataclass, field
import re
from typing import Any

_INPUT_REQUEST = re.compile(
    r"(?:would you like me to|shall I|should I|may I|can I)\s+(?:continue|proceed|start|implement|fix|make|run|go ahead)"
    r"|(?:do you (?:want|wish)|are you (?:sure|ready))\b[^\n]{0,180}\?"
    r"|(?:please|waiting for|awaiting|need (?:your|user))[^\n]{0,80}(?:confirm|approval|permission|input|response)"
    r"|(?:confirm|approve|allow|continue|proceed)[^\n]{0,60}(?:\[y/n\]|\[Y/n\]|\(y/n\)|\[yes/no\])"
    r"|(?:是否|要不要|需要我|可以|能否)[^\n]{0,60}(?:继续|开始|执行|实现|修改|修复|运行|确认)[^\n]{0,30}[？?]"
    r"|(?:请(?:你|您|用户)?(?:先|明确|手动|人工)?|等待(?:你|您|用户)?的?|需要(?:你|您|用户)(?:先|明确|手动|人工)?)(?:确认|批准|授权|回复|选择|提供)[^\n。！？；]{0,70}",
    re.IGNORECASE,
)

def input_request(text: str) -> str:
    """Identify an explicit request to pause for a person's answer."""
    match = _INPUT_REQUEST.search(text)
    return match.group(0).strip() if match else ""


@dataclass
class Verdict:
    status: str
    summary: str = ""
    done: list[str] = field(default_factory=list)
    gaps: list[str] = field(default_factory=list)
    next_actions: list[str] = field(default_factory=list)
    evidence: list[str] = field(default_factory=list)
    blockers: list[str] = field(default_factory=list)
    raw: str = ""
    parse_error: str = ""
    structured: bool = False
    scope: str = "requirement"
    module_ids: list[str] = field(default_factory=list)
    modules: list[dict] = field(default_factory=list)
    issue_resolutions: list[dict] = field(default_factory=list)

    task_id: str = ""
    task_status: str = ""
    next_task: dict | None = None
    supplemental_checks: list[dict] = field(default_factory=list)
    git_tree_checks: list[dict] = field(default_factory=list)
    field_handoffs: list[dict] = field(default_factory=list)
    repair_steps: list[dict] | None = None
    plan_changes: list[dict] = field(default_factory=list)

    def to_dict(self) -> dict[str, Any]:
        data = asdict(self)
        data.pop("raw", None)
        data.pop("parse_error", None)
        data.pop("structured", None)
        if not self.supplemental_checks:
            data.pop('supplemental_checks')
        if not self.git_tree_checks:
            data.pop('git_tree_checks')
        if not self.field_handoffs:
            data.pop('field_handoffs')
        if self.repair_steps is None:
            data.pop('repair_steps')
        if not self.plan_changes:
            data.pop('plan_changes')
        if not self.task_id and not self.task_status and self.next_task is None:
            for key in ("task_id", "task_status", "next_task"):
                data.pop(key)
        return data
