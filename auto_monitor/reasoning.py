"""Typed per-role reasoning settings, separate from CLI permission overrides."""
FIELDS = ('reasoning_effort', 'reviewer_reasoning_effort', 'referee_reasoning_effort')
LEVELS = ('', 'low', 'medium', 'high', 'xhigh')


def value(effort, provider):
    if not isinstance(effort, str) or effort not in LEVELS:
        raise ValueError('推理强度须为沿用配置、low、medium、high 或 xhigh。')
    if effort and provider != 'codex':
        raise ValueError('当前仅原生 Codex 支持单独设置推理强度；请切换 Codex 或选择沿用执行器配置。')
    return effort


def settings(data, worker, reviewer):
    return {key: value(data[key], worker if key == FIELDS[0] else reviewer)
            for key in FIELDS if key in data}


def snapshot(config):
    return {key: getattr(config, key) or '' for key in FIELDS}


def arguments(argv):
    result = {}
    tokens = iter(argv or [])
    for token in tokens:
        flag, equal, effort = token.partition('=')
        key = flag.removeprefix('--').replace('-', '_')
        if key in FIELDS:
            result[key] = effort if equal else next(tokens, '')
    return result


def restore(config, state):
    saved = state.get('reasoning_efforts', {})
    if not isinstance(saved, dict):
        raise ValueError('保存的推理强度配置无效。')
    for key in FIELDS:
        if getattr(config, key) is None:
            setattr(config, key, saved.get(key, ''))
        value(getattr(config, key), config.provider.name if key == FIELDS[0] else config.reviewer.name)


def apply(prepared, provider, effort):
    value(effort or '', provider)
    if effort:
        # Generated from a closed enum, after validate_review. This cannot
        # override read-only permissions or inject arbitrary Codex config.
        if prepared.argv[-1:] != ['-']:
            raise ValueError('Codex 启动参数不符合推理强度配置要求。')
        prepared.argv[-1:-1] = ['-c', f'model_reasoning_effort="{effort}"']
    return prepared
