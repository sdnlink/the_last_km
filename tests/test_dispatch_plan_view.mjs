import assert from 'node:assert/strict';
import {test} from 'node:test';
import {dispatchPlanHTML} from '../console/static/dispatch-plan.js';

test('dispatch rows show full reviewer tasks, dependencies and verification without HTML injection',()=>{
 const value={plan_state:'ready',complete:true,items:[{status:'waiting',position:7,criteria:[{id:'req:1:1',text:'Expected behavior'}],task:{id:'F7',module_id:'main',objective:'<script>bad</script>',file:'app.py',symbol:'run',inputs:'Full inputs',outputs:'Full outputs',boundaries:['Boundary'],verification:['Check negative path'],depends_on:['F6'],check_ids:['check:1'],test_files:['tests/test_app.py'],edit_files:['routes.json','<resource>.json']}}]};
 const html=dispatchPlanHTML(value);
 assert.doesNotMatch(html.rows,/<script>/);assert.match(html.rows,/&lt;script&gt;/);
 for(const text of ['F7','待派发','Full inputs','Full outputs','Boundary','Check negative path','F6','Expected behavior','tests/test_app.py','routes.json','&lt;resource&gt;.json','允许整文件修改'])assert.ok(html.rows.includes(text));
 assert.match(html.rows,/data-key="dispatch:F7"/);
 assert.match(html.notice,/完整函数计划/);
});
test('missing and unready full plans explain why the known tasks are incomplete',()=>{
 assert.match(dispatchPlanHTML({plan_state:'not_generated',complete:false,items:[]}).notice,/尚未生成/);
 assert.match(dispatchPlanHTML({plan_state:'needs_review',complete:true,items:[]}).notice,/暂不启动/);
 assert.match(dispatchPlanHTML({plan_state:'ready',complete:true,items:[]}).rows,/当前筛选下没有派单/);
});
test('accepted rows render their recorded timestamp and identify historical reviewer fallback',()=>{
 const task={id:'F1',module_id:'main',objective:'Verify',file:'app.py',symbol:'run',inputs:'input',outputs:'output'};
 const data={plan_state:'ready',complete:true,items:[{status:'accepted',position:1,accepted_round:2,
  task,at:'2026-12-03T03:00:00Z',time_source:'reviewer_report'}]};
 const html=dispatchPlanHTML(data).rows;
 assert.match(html,/<time[^>]*datetime="2026-12-03T03:00:00Z"/);
 assert.match(html,/原 Reviewer 接收时间/);assert.doesNotMatch(html,/时间未记录/);
});
