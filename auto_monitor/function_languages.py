"""Offline availability of optional native language parsers."""

from dataclasses import dataclass
from functools import lru_cache


@dataclass(frozen=True)
class Rule:
    label: str
    suffixes: str


# Metadata for the retained offline parser availability diagnostic.
RULES = {
    'typescript': Rule('TypeScript', '.ts .mts .cts'),
    'tsx': Rule('TSX', '.tsx'),
    'go': Rule('Go', '.go'),
    'rust': Rule('Rust', '.rs'),
    'java': Rule('Java', '.java'),
    'c': Rule('C', '.c'),
    'cpp': Rule('C++', '.cc .cpp .cxx .h .hh .hpp .hxx'),
    'csharp': Rule('C#', '.cs'),
    'kotlin': Rule('Kotlin', '.kt .kts'),
    'swift': Rule('Swift', '.swift'),
    'ruby': Rule('Ruby', '.rb'),
    'php': Rule('PHP', '.php'),
    'lua': Rule('Lua', '.lua'),
    'bash': Rule('Bash', '.sh .bash'),
}


@lru_cache(maxsize=len(RULES))
def _language(name):
    # The pinned extra ships local native grammars and never downloads them
    # at task time. No parser or plugin is loaded from the target repository.
    from tree_sitter_language_pack import get_language
    return get_language(name)


def parser(name):
    try:
        from tree_sitter import Parser
        return Parser(_language(name))
    except (ImportError, OSError, RuntimeError, ValueError) as exc:
        raise ValueError(f"{RULES[name].label} parser unavailable; install auto-monitor[languages] "
                         "in the monitor Python environment") from exc


def availability():
    found = {}
    for name, rule in RULES.items():
        try:
            parser(name)
            available = True
        except ValueError:
            available = False
        found[rule.label] = {'extensions': rule.suffixes.split(), 'available': available}
    return found
