"""Read-only reviewer elaboration; preserve the person's original scope."""
import json
import re
import hashlib

MAX_CYCLES = 32


def requirement_hash(text):
    return hashlib.sha256(text.replace('\r\n', '\n').replace('\r', '\n').strip().encode()).hexdigest()

SCHEMA = {'type':'object','additionalProperties':False,'properties':{
    'status':{'type':'string','enum':['ready','needs_input'],'description':'ready means the next authorized increment can proceed, not final delivery acceptance.'},
    'summary':{'type':'string'},'refined_requirement':{'type':'string'},
    'acceptance_criteria':{'type':'array','items':{'type':'string'}},
    'constraints':{'type':'array','items':{'type':'string'}},
    'assumptions':{'type':'array','items':{'type':'string'}},
    'blockers':{'type':'array','items':{'type':'string'},'description':'Only problems preventing the next increment now. Must be [] for ready. Record later verification/external gates in constraints.'}},
    'required':['status','summary','refined_requirement','acceptance_criteria','constraints','assumptions','blockers']}


def parse(text, *, context_only=False):
    value=json.loads(text)
    if not isinstance(value,dict) or set(value)!=set(SCHEMA['required']):
        raise ValueError('Requirement elaboration has missing or unknown fields')
    if value['status'] not in ('ready','needs_input'):
        raise ValueError('Invalid elaboration status')
    for key in ('summary','refined_requirement'):
        if not isinstance(value[key],str) or not value[key].strip() or len(value[key])>16000:
            raise ValueError('Missing substantive '+key)
    for key in ('acceptance_criteria','constraints','assumptions','blockers'):
        if not isinstance(value[key],list) or len(value[key])>60 or any(not isinstance(v,str) or not v.strip() or len(v)>2000 for v in value[key]):
            raise ValueError('Invalid '+key)
    if not context_only and value['status']=='ready' and (not value['acceptance_criteria'] or value['blockers']):
        raise ValueError('Ready elaboration needs acceptance criteria and no unresolved blockers')
    return value


def requests_follow_up(text):
    """True only when the saved request asks for another requirement after delivery.

    Ordinary tasks still finish when the current requirement is accepted. A
    follow-up is another reviewed requirement inside the same run, not a queue
    and not another repair round for the same defect.
    """
    if not isinstance(text, str) or not text.strip():
        return False
    markers = (
        '继续下一轮功能需求补充',
        '继续下一轮需求补充',
        '下一轮功能需求补充',
        '下一轮需求补充',
        'continuewithanotherrequirement',
        'continuewiththenextrequirement',
        'nextrequirementelaboration',
    )
    authorized = False
    for clause in re.split(r'[。！？!?;；\n]', text):
        normalized = ''.join(clause.split()).lower()
        for marker in markers:
            position = normalized.find(marker)
            if position < 0:
                continue
            prefix = normalized[:position]
            # A mentioned feature is not permission to start another task when
            # the same instruction explicitly forbids that continuation.
            if (re.search(r'不要|无需|禁止|不得|不必|不再|不需要|不允许|停止|取消', prefix)
                    or re.search(r"donot|don't|never|without|noneedto|notto|mustnot|stop|cancel", prefix)):
                return False
            authorized = True
    return authorized
