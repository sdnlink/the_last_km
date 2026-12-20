"""Build requirement and check references for role input; no acceptance gates."""

def requirement_criteria(brief):
    return {f"req:{brief.get('cycle', 1)}:{i}": text
            for i, text in enumerate(brief.get('acceptance_criteria', []), 1)}


def catalog(checks, modules, module_id=None, *, root=None, task=None, regressions=()):
    result = {f'check:{i}': command for i, command in enumerate(checks, 1)}
    for key, item in modules.items():
        if module_id is None or key == module_id:
            result.update({f'{key}:check:{i}': command
                           for i, command in enumerate(item.get('checks', []), 1)})
    if root is not None:
        from auto_monitor.local_tests import catalog as local_catalog
        if task:
            result.update(local_catalog(root, task))
        result.update({key.replace('auto:', 'regression:', 1): value for key, value in
                       local_catalog(root, {'test_files':list(regressions)}).items()})
    return result
