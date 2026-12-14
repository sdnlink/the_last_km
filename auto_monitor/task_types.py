"""Task categories shared by the console and runner."""

from pathlib import Path
from auto_monitor.skills import guidance as skill_guidance

TASK_TYPES = ('code', 'documentation', 'service', 'deployment', 'other')

NON_FUNCTION_TASK_TYPES = ('documentation', 'deployment')


def guidance(task_type, stage):
    """Describe deliverables without introducing a separate acceptance engine."""
    if task_type == 'code' and stage in ('plan', 'coverage', 'execute', 'review', 'merge_execute', 'merge_review'):
        return (Path(__file__).with_name('engineering_standards.md').read_text(encoding='utf-8')
                + '\n' + skill_guidance('software-engineering'))
    if task_type == 'documentation':
        return ('文档任务以用户要求的分析报告或文档修改为交付物。保留原始材料，区分原文证据、推断和实际产品行为。'
                '报告准确记录的产品缺陷和未验证范围可以作为文档结论；不要把原范围外的产品修复作为文档验收前提。'
                'Worker 在允许位置交付报告并返回 submit；Reviewer 只读核对内容、引用与需求覆盖后决定 accept 或 revise。')
    if task_type == 'deployment':
        return ('部署任务按获准范围规划预检、构建、打包、部署和运行验证。Worker 执行操作，保存实际版本、产物摘要、'
                '目标服务状态及脱敏原始日志到 execution_root，并通过 execution_results 返回。Reviewer 只读核对这些实际证据；'
                '本地测试通过不能证明远端部署成功。恢复时先核对已完成阶段和现场状态，避免重复部署。'
                '已有授权继续有效，不能扩大外部操作范围，也不能将凭据写入日志。')
    return ''
