"""Validate native provider/model overrides for a single stopped task."""
import argparse
from types import SimpleNamespace
from auto_monitor.cli import build_parser
from auto_monitor.providers import resolve_provider
from auto_monitor.supervisor import RunConfig,Supervisor
from auto_monitor.reasoning import FIELDS, value as reasoning_value

FLAGS={'-p','--provider','--reviewer','--model','--reviewer-model','--mode','--reviewer-mode'}
FLAGS.update('--'+key.replace('_','-') for key in FIELDS)

def prepare(arguments,data,cwd,*,settings_path=None):
    if set(data)-{'provider','reviewer','model','reviewer_model',*FIELDS}:raise ValueError('只允许修改 worker/reviewer 执行器、模型和各角色推理强度')
    parser=build_parser()
    def invalid(message):raise ValueError('原始启动参数无效：'+message)
    parser.error=invalid
    for action in parser._actions:
        if isinstance(action,argparse._SubParsersAction):
            for child in action.choices.values():child.error=invalid
    args=parser.parse_args(arguments)
    values={k:data.get(k,getattr(args,k) or '') for k in ('provider','reviewer','model','reviewer_model')}
    for k,v in values.items():
        if not isinstance(v,str) or '\0' in v or len(v)>200:raise ValueError('角色或模型格式无效')
        values[k]=v.strip()
    supported={'codex','claude','grok','gemini','cursor','antigravity','copilot','kimi','hermes','codebuddy','glm','deepseek'}
    if any(v not in supported for v in (values['provider'],values['reviewer'],args.provider,args.reviewer)):
        raise ValueError('临时角色切换仅支持原生执行器，不支持 daemon 或自定义命令')
    if values['provider']!=args.provider and args.extra_arg or values['reviewer']!=args.reviewer and args.reviewer_extra_arg:
        raise ValueError('原任务有后端附加参数，不能跨执行器复用；请建立后续任务')
    modes={k:getattr(args,k) if values['provider' if k=='mode' else 'reviewer']==getattr(args,'provider' if k=='mode' else 'reviewer') else '' for k in ('mode','reviewer_mode')}
    efforts={}
    for key in FIELDS:
        role='provider' if key=='reasoning_effort' else 'reviewer'
        inherited=getattr(args,key) or ''
        if values[role]!=getattr(args,role):
            inherited=''
        efforts[key]=reasoning_value(data.get(key,inherited),values[role])
    worker=resolve_provider(values['provider'],mode=modes['mode'],settings_path=settings_path)
    reviewer=resolve_provider(values['reviewer'],mode=modes['reviewer_mode'],role='reviewer',settings_path=settings_path);reviewer.validate_review(args.reviewer_extra_arg)
    config=RunConfig('',cwd,worker,reviewer=reviewer,review_isolation=args.review_isolation,worker_isolation=args.worker_isolation,
                     protect_paths=args.protect,extra_args=args.extra_arg,reviewer_extra_args=args.reviewer_extra_arg)
    output=[];skip=False
    for arg in arguments:
        if skip:skip=False;continue
        if arg.split('=',1)[0] in FLAGS:
            skip='=' not in arg;continue
        output.append(arg)
    for k,v in {**values,**modes,**efforts}.items():
        if k in FIELDS:
            output.append('--'+k.replace('_','-')+'='+v)
            continue
        if v:output.append('--'+k.replace('_','-')+'='+v)
    return output,{**values,**efforts},Supervisor._provider_config(SimpleNamespace(config=config))
