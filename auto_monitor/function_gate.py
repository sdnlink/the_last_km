"""Build requirement and check references for role input; no acceptance gates."""

def criteria(modules, module_id):
    return {f'{module_id}:{i}': text
            for i, text in enumerate(modules[module_id]['acceptance'], 1)}


def requirement_criteria(brief):
    return {f"req:{brief.get('cycle', 1)}:{i}": text
            for i, text in enumerate(brief.get('acceptance_criteria', []), 1)}


def known_criteria(modules, brief):
    # A shared function can substantiate multiple existing modules. References
    # describe evidence; they never expand its assigned file/symbol permissions.
    return requirement_criteria(brief) | {key:text for module_id in modules
                                          for key,text in criteria(modules,module_id).items()}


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
