"""Render only the requested console page inside the shared navigation shell."""

import html
import re
from functools import lru_cache
from pathlib import Path
from console.localization import translate, translate_html


STATIC = Path(__file__).with_name('static')
PAGES = {
    'overview': ('工作概览', '查看全部运行任务，掌握当前工作与资源概况。'),
    'tasks': ('开发任务', '查看任务列表，进入对应任务工作详情。'),
    'progress': ('实时进展', '选择一个具体任务，持续跟进当前轮次与最新结果。'),
    'resources': ('资源监控', '查看主机和任务的实际资源占用。'),
    'detail': ('任务工作详情', '查看角色工作、执行结论、需求与 Git 追溯记录。'),
    'setup': ('初始化 / Agent 管理', '选择执行器、安装 CLI，并配置模型和认证。'),
}
DETAIL_SECTIONS = {
    'queue': ('需求队列', '查看当前需求、等待处理的需求及其执行顺序。'),
    'conclusions': ('交互结论', '按轮次查看 worker 执行结论与 reviewer 审查结论。'),
    'git': ('Git 追溯', '查看项目提交、改动与审计记录。'),
    'requirements': ('需求与验收信息', '查看原始需求、完成标准、验收结果与审计问题。'),
    'logs': ('执行日志 · 原始输出', '查看 worker、reviewer 与监督器的原始执行输出。'),
}


def navigation(page, task_id, section):
    def link(href, label, icon, key, *, count=False):
        badge = '<span id="nav-count" hidden class="nav-count">0</span>' if count else ''
        return (f'<a class="nav-item" href="{href}" data-nav-key="{key}" title="{label}">'
                f'<svg aria-hidden="true"><use href="#i-{icon}"/></svg><span>{label}</span>{badge}</a>')

    return ('<div class="nav-section"><p>工作空间</p>'
            + link('/overview', '工作概览', 'grid', 'overview')
            + link('/tasks', '开发任务', 'task', 'tasks', count=True)
            + link('/progress', '实时协作', 'terminal', 'progress')
            + link('/resources', '资源监控', 'server', 'resources') + '</div>'
            + '<div class="nav-section"><p>配置</p>'
            + link('/setup', 'Agent 管理', 'chip', 'setup') + '</div>')


def page_route(path: str) -> tuple[str, str, str] | None:
    if path == '/':
        return 'overview', '', ''
    if path.strip('/') in PAGES and path.count('/') == 1 and path != '/detail':
        return path[1:], '', ''
    match = re.fullmatch(r'/tasks/([0-9a-f]{32}|ext-[0-9a-f]{20})(?:/(queue|conclusions|git|requirements|logs))?', path)
    return ('detail', match[1], match[2] or 'home') if match else None


@lru_cache(maxsize=64)
def _page_template(static_dir: Path, page: str, section: str, language: str) -> tuple[str, str, str]:
    shell = (static_dir / 'index.html').read_text(encoding='utf-8')
    content = (static_dir / 'pages' / (page + '.html')).read_text(encoding='utf-8')
    title, subtitle = PAGES[page]
    if page == 'detail':
        section_content = (static_dir / 'pages' / f'detail-{section}.html').read_text(encoding='utf-8')
        if section != 'home':
            title, subtitle = DETAIL_SECTIONS[section]
        tabs = '<nav id="detail-menu" class="task-tabs" aria-label="当前任务内容">' + ''.join(
            f'<a href="/tasks/__TASK_ID__{suffix}"' + (' class="active" aria-current="page"' if key == section else '')
            + f'>{label}</a>' for key, suffix, label in [
                ('home', '', '概览'), ('queue', '/queue', '需求队列'), ('conclusions', '/conclusions', '交互结论'),
                ('git', '/git', 'Git 记录'), ('requirements', '/requirements', '需求与验收'),
                ('logs', '/logs', '原始日志')]) + '</nav>'
        content = (content.replace('<!-- DETAIL_BACK -->', '<a class="detail-back" href="/tasks">← 返回开发任务</a>')
                   .replace('<!-- DETAIL_TABS -->', tabs).replace('<!-- DETAIL_CONTENT -->', section_content))
    if '<!-- SUPERVISION_FORM -->' in content:
        content = content.replace('<!-- SUPERVISION_FORM -->', (static_dir / 'fragments/supervision.html').read_text(encoding='utf-8'))
    styles = [page]
    if page in {'detail', 'progress'}:
        styles.insert(0, 'work')
    shell = shell.replace('<!-- PAGE_CONTENT -->', content).replace('<!-- SIDE_NAVIGATION -->', navigation(page, '', section))
    shell = translate_html(shell, language)
    shell = shell.replace('<!-- PAGE_STYLES -->', '\n'.join(f'<link rel="stylesheet" href="/pages/{name}.css" />' for name in styles))
    return shell, translate(title, language), translate(subtitle, language)


def render_page(page: str, task_id: str, section: str, cwd: Path, *, needs_setup=False, language='zh-CN') -> bytes:
    shell, title, subtitle = _page_template(STATIC, page, section, language)
    replacements = {
        '__PAGE__': page, '__TASK_ID__': task_id, '__DETAIL_SECTION__': section,
        '__NEEDS_SETUP__': 'true' if needs_setup else 'false',
        '__WORKSPACE__': str(cwd), '__PAGE_TITLE__': title,
        '__PAGE_SUBTITLE__': subtitle, '__LANGUAGE__': language,
    }
    for key, value in replacements.items():
        shell = shell.replace(key, html.escape(value, quote=True))
    return shell.encode('utf-8')


def asset(path: str) -> tuple[Path, str] | None:
    common = {'app.js', 'core.js', 'ui.js', 'task-view.js', 'pagination.js', 'dialogs.js', 'requirement-queue.js', 'dispatch-plan.js', 'protocol-pipeline.js', 'i18n.js', 'translations.js', 'style.css', 'dialogs.css', 'favicon.svg', 'supervision.js'}
    name = path.removeprefix('/')
    allowed = name in common or name in {'attachments.js', 'reasoning.js'}
    if name.startswith('pages/'):
        base, dot, extension = name[6:].partition('.')
        allowed = base in {*PAGES, 'work'} and extension in {'js', 'css'} and bool(dot)
    if name.startswith('fragments/'):
        allowed = name[10:] in {'create.html', 'direction.html', 'requirement-queue.html', 'confirm.html', 'git.html', 'resume.html', 'delete.html', 'roles.html', 'migrate.html'}
    target = STATIC / name
    if not allowed or not target.is_file():
        return None
    mime = {'.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.html': 'text/html'}[target.suffix]
    return target, mime + '; charset=utf-8'
