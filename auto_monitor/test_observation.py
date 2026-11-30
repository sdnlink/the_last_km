"""Add read-only observations to an isolated copy of a Rust test."""

import json
import re


SCHEMA = {'type': 'array', 'maxItems': 12, 'items': {
    'type': 'object', 'additionalProperties': False,
    'properties': {'line': {'type': 'string'},
                   'values': {'type': 'array', 'maxItems': 12, 'items': {'type': 'string'}}},
    'required': ['line', 'values'],
}}
VALUE = r'(?:r#)?[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*'
RESULT_ASSERT = re.compile(r'^\s*assert!\((.+)\.is_err\(\)\);$')
VALUE_ASSERT = re.compile(r'^\s*assert_eq!\((.+?)\.unwrap\(\), .*\);$')


def valid(points):
    return (isinstance(points, list) and len(points) <= 12
            and all(isinstance(point, dict) and set(point) == {'line', 'values'}
                    and isinstance(point['line'], str) and 0 < len(point['line']) <= 500
                    and all(char.isprintable() or char == '\t' for char in point['line'])
                    and isinstance(point['values'], list) and len(point['values']) <= 12
                    and all(isinstance(value, str) and len(value) <= 100 and re.fullmatch(VALUE, value)
                            for value in point['values'])
                    and (point['values'] or RESULT_ASSERT.fullmatch(point['line'])
                         or VALUE_ASSERT.fullmatch(point['line']))
                    for point in points)
            and len({point['line'] for point in points}) == len(points))


def instrument(source, points):
    if not points or not valid(points) or len(source) > 128 * 1024:
        raise ValueError('观测请求须指定原测试中的完整代码行和可读取的变量。')
    lines = source.decode('utf-8').splitlines(keepends=True)
    original = [line.rstrip('\r\n') for line in lines]
    for number, point in enumerate(points, 1):
        line = point['line']
        if original.count(line) != 1:
            raise ValueError('观测位置在原测试中须恰好出现一次。' + line)
        index = original.index(line)
        ending = lines[index][len(line):]
        label = f'watcher_observation={number}'
        if values := point['values']:
            log_format = json.dumps(label + ' ' + ' '.join(value + '={:?}' for value in values))
            args = ', '.join('&' + value for value in values)
            lines[index] = f'::std::eprintln!({log_format}, {args});' + (ending or '\n') + lines[index]
            continue
        # Inspect the original Result in place, keeping its expression and assertion.
        error_assert = RESULT_ASSERT.fullmatch(line)
        match = error_assert or VALUE_ASSERT.fullmatch(line)
        method = 'inspect_err' if error_assert else 'inspect'
        at = match.end(1)
        lines[index] = (line[:at] + f'.{method}(|value| ::std::eprintln!("{label} result={{:?}}", value))'
                        + line[at:] + ending)
    return ''.join(lines).encode('utf-8')
