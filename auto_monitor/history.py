"""Retain a recent window of monitor-owned artifacts and round records."""

import re
from pathlib import Path


PROTOCOL_ROLE = r'(?:worker-(?:execute|merge_execute)|reviewer-(?:plan|coverage|review|merge_review)|referee-recover)-[1-9][0-9]*'
ROLE_ARTIFACT = rf'(?:worker|referee|reviewer(?:-repair-\d+|-preflight)?|{PROTOCOL_ROLE})'
_ARTIFACT = re.compile(rf"^(\d+)-{ROLE_ARTIFACT}(?:-prompt\.md|-text\.md|\.log)$|^(\d+)-(?:check-\d+(?:-attempt-\d+)?\.log|checks-attempt-\d+\.json|dispatch-execution\.json)$")
_REFERENCE = re.compile(rf'(?<![\w.-])(\d+-(?:{ROLE_ARTIFACT}(?:-text\.md|\.log)'
                        r'|check-\d+(?:-attempt-\d+)?\.log|checks-attempt-\d+\.json|dispatch-execution\.json))(?:\.gz)?(?![\w.-])')


def referenced_artifacts(texts):
    return {match[1] for text in texts for match in _REFERENCE.finditer(text)}


def prune_files(run_dir: Path, first_round: int, *, protected_rounds=(), protected_files=()) -> int:
    removed = 0
    for path in run_dir.iterdir():
        name = path.name.removesuffix('.gz')
        matched = _ARTIFACT.fullmatch(name)
        if not matched or name in protected_files:
            continue
        index = int(matched[1] or matched[2])
        if index < first_round and index not in protected_rounds and path.is_file() and not path.is_symlink():
            path.unlink()
            removed += 1
    return removed
