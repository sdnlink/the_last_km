import assert from 'node:assert/strict';
import {test} from 'node:test';
import {reasoningChoices,reasoningPayload} from '../console/static/reasoning.js';
const field=value=>({value,options:['inherit','','low','medium','high','xhigh'].map(value=>({value,disabled:false}))});
test('each role keeps its own selection and unsupported backends clear explicit efforts',()=>{
 const form={elements:{reasoning_effort:field('low'),reviewer_reasoning_effort:field('high'),referee_reasoning_effort:field('xhigh')}};
 reasoningChoices(form,{worker:'codex',reviewer:'codex'});
 assert.equal(form.elements.reasoning_effort.value,'low');assert.equal(form.elements.referee_reasoning_effort.value,'xhigh');
 reasoningChoices(form,{worker:'codex',reviewer:'claude'});
 assert.equal(form.elements.reasoning_effort.value,'low');assert.equal(form.elements.reviewer_reasoning_effort.value,'');
 assert.ok(form.elements.reviewer_reasoning_effort.options.find(o=>o.value==='high').disabled);
});
test('resume distinguishes no change from explicitly clearing a saved setting',()=>{
 assert.deepEqual(reasoningPayload({reasoning_effort:'inherit',reviewer_reasoning_effort:'',referee_reasoning_effort:'high'},{resume:true}),
  {reviewer_reasoning_effort:'',referee_reasoning_effort:'high'});
 assert.throws(()=>reasoningPayload({reasoning_effort:'invalid'}),/推理强度/);
});
