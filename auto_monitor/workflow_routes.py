# AM-CONTRACT FLOW-17: 首次读取共享活动路由并缓存，保留缺失或非法配置的错误。 验收 FLOW1。
# AM-CONTRACT FLOW-18: 将旧 Python 阶段映射到活动规则。 验收 FLOW1。
# AM-CONTRACT FLOW-19: 取得当前阶段的兼容角色动作。 验收 FLOW1。
# AM-CONTRACT FLOW-20: 按共享规则核对后继。 验收 FLOW2。
"""Active workflow routing for the compatibility entry points."""
from functools import lru_cache
import json
from pathlib import Path
import sysconfig


@lru_cache(maxsize=1)
def rules():
    source = Path(__file__).resolve().parent.parent / 'pipeline' / 'routing.yaml'
    if not source.is_file():
        source = Path(sysconfig.get_path('data')) / 'share' / 'auto-moniter' / 'routing.yaml'
    table = json.loads(source.read_text(encoding='utf-8'))['workflow']
    if table['version'] != 1:
        raise ValueError('不支持此流水线路由版本')
    return table


def stage(name):
    table = rules()
    return table['stages'][table['aliases'].get(name, name)]


def actions(stage_name):
    entry = stage(stage_name)
    supported = rules()['compatibility']['reports'][entry['report']]
    return set(supported).intersection(entry['routes'][entry['role']])


def transition(current, actor, action, target):
    table = rules()
    target_name = table['aliases'].get(target, target)
    if target_name not in stage(current)['routes'].get(actor, {}).get(action, ()):
        raise ValueError(f'当前流水线未登记交接 {current}/{actor}/{action} → {target}')
    return target
