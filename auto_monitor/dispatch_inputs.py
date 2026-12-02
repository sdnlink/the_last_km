"""Local readiness inputs and exact checkpoint binding for deferred assignments."""

import json
import os
from pathlib import Path
import time

from auto_monitor.paths import PROJECT_STATE_NAMES
from auto_monitor import candidate_checks, readiness_proof
from auto_monitor.quality import relative_path
from auto_monitor.workspace import workspace_fingerprint

WAIT_FILE = 'dispatch-input-wait.json'
DELIVERY_WAIT_FILE = 'delivery-input-wait.json'


def validate_readiness(spec):
    if set(spec) != {'path', 'environment', 'executor', 'max_age_s'}:
        raise ValueError('环境准备回执须配置路径、环境、执行方和有效期。')
    path = spec['path']
    relative_path(path)
    parts = Path(path).parts
    if len(path) > 2000 or len(parts) < 2 or parts[0] not in PROJECT_STATE_NAMES:
        raise ValueError('环境准备回执须保存在工作区的 .auto-monitor 目录内。')
    if (not all(isinstance(spec[key], str) and 0 < len(spec[key].strip()) <= 100
                and not any(ord(char) < 32 for char in spec[key]) for key in ('environment', 'executor'))
            or type(spec['max_age_s']) is not int or not 1 <= spec['max_age_s'] <= 86400):
        raise ValueError('环境和执行方须使用有效标识，有效期须为 1 至 86400 秒。')
