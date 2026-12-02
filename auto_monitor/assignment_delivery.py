"""Parse cross-repository inputs passed to protocol roles."""
from pathlib import Path
from auto_monitor import function_tasks


def contracts(value):
    if not isinstance(value, list) or len(value) > function_tasks.MAX_PLAN_TASKS:
        raise ValueError('跨仓派单合同必须是有效的派单列表。')
    tasks = [function_tasks.validate(item) for item in value]
    result = {item['id']: item for item in tasks}
    if len(result) != len(tasks) or any(item['delivery_scope'] == 'requirement' for item in tasks):
        raise ValueError('跨仓派单合同必须使用唯一编号，需求总验收由原任务负责。')
    return result


def links(values):
    if not isinstance(values, list) or len(values) > 200:
        raise ValueError('跨仓关联须为列表，最多 200 条。')
    result = {}
    for value in values:
        if not isinstance(value, str) or len(value) > 4096 or '\0' in value or '=' not in value:
            raise ValueError('跨仓关联应填写为「派单编号=运行目录绝对路径」。')
        ident, name = value.split('=', 1)
        if not function_tasks.identifier(ident) or ident in result or not Path(name).is_absolute():
            raise ValueError('跨仓关联需要互不重复的派单编号和运行目录绝对路径。')
        result[ident] = Path(name).resolve()
    return result
