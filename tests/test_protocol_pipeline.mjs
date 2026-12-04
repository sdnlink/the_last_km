import assert from 'node:assert/strict';
import {test} from 'node:test';
import {protocolPipelineHTML,assignmentAcceptanceText} from '../console/static/protocol-pipeline.js';

test('repeated review counters and arbitration cause are shown with escaped user content',()=>{
 const html=protocolPipelineHTML({id:'a',pipeline_mode:'protocol',protocol_pipeline:{phase:'recover',
  review_guard:[{task_id:'<unsafe>',stage:'review',since_arbitration:11,arbitrations:1}],
  review_arbitration:{status:'requested',reason:'同一派单未通过审查超过 10 次',at:'2026-12-03T12:00:00Z'}}});
 assert.match(html,/重复审查约束/);assert.match(html,/11 \/ 10/);assert.match(html,/等待 Referee 仲裁/);
 assert.match(html,/&lt;unsafe&gt;/);assert.doesNotMatch(html,/<unsafe>/);
 assert.match(html,/2026-12-03T12:00:00Z/);
});

test('accepted protocol assignments are distinguished from historical semantic reviews',()=>{
 assert.equal(assignmentAcceptanceText({protocol_approval:{version:1}}),'Reviewer 已接收 Worker 执行报告');
 assert.equal(assignmentAcceptanceText({}),'历史语义审核');
 assert.match(assignmentAcceptanceText({verification:{'check:1':'001-check-01.log'}}),/check:1.*001-check-01.log/);
});

test('protocol UI distinguishes Worker results from Reviewer acceptance and escapes text',()=>{
 const task={id:'abc',pipeline_mode:'protocol',run_dir:'/run/task',updated_at:'2026-12-02T03:00:00Z',
  protocol_pipeline:{phase:'review',round:70,worker_report_round:69,worker_report_root:'/run/task/worker-execution/69',
   requests:['<script>bad</script>'],worker_report:{summary:'实际执行',execution_results:[{
    status:'failed',command:'echo <unsafe>',check_id:'check:1',exit_code:7,stdout:'raw.txt',stderr:'/etc/passwd',artifacts:[]}]},
   reviewer_report:{action:'revise',summary:'需要补验'}}};
 const html=protocolPipelineHTML(task);
 assert.match(html,/Worker 报告失败/);assert.match(html,/Reviewer 正在审核/);
 assert.match(html,/69%2Fraw.txt/);assert.doesNotMatch(html,/70%2Fraw.txt/);
 assert.match(html,/&lt;script&gt;/);assert.doesNotMatch(html,/<script>/);
 assert.match(html,/实际退出码：7/);assert.match(html,/需要补验/);
 assert.doesNotMatch(html,/worker-artifact[^" ]*passwd/);
});
test('legacy tasks do not display protocol execution claims',()=>{
 assert.equal(protocolPipelineHTML({pipeline_mode:'legacy'}),'');
});
test('project execution artifacts use console links while unrelated absolute paths stay plain text',()=>{
 const task={id:'abc',pipeline_mode:'protocol',run_dir:'/run/task',protocol_pipeline:{round:69,
  execution_base:'/project/.worker-execution/task',worker_report:{summary:'result',execution_results:[{
   status:'passed',command:'test',exit_code:0,stdout:'/project/.worker-execution/task/69/raw.txt',
   stderr:'/run/task/worker-execution/69/err.txt',artifacts:['/project/private.txt']}]}}};
 const html=protocolPipelineHTML(task);
 assert.match(html,/69%2Fraw.txt/);assert.match(html,/69%2Ferr.txt/);
 assert.doesNotMatch(html,/worker-artifact[^" ]*private/);
});
test('main merge status shows its exact commit and completion time',()=>{
 const html=protocolPipelineHTML({id:'task',pipeline_mode:'protocol',protocol_pipeline:{phase:'merge_review',
  main_merge:{status:'merged',commit:'abc123',merged_at:'2026-12-03T03:00:00Z'}}});
 assert.match(html,/Reviewer 正在审核 main 合并验证/);assert.match(html,/已合并到 main/);
 assert.match(html,/abc123/);assert.match(html,/2026-12-03T03:00:00Z/);
});
test('merge status uses the recorded source branch and escapes its name',()=>{
 const render=branch=>protocolPipelineHTML({id:'task',pipeline_mode:'protocol',protocol_pipeline:{phase:'merge_review',
  main_merge:{target_ref:'refs/heads/'+branch,status:'merged',commit:'abc123'}}});
 assert.match(render('master'),/Reviewer 正在审核 master 合并验证/);
 assert.match(render('master'),/已合并到 master/);
 assert.doesNotMatch(render('master'),/合并到 main/);
 assert.match(render('<unsafe>'),/&lt;unsafe&gt;/);
 assert.doesNotMatch(render('<unsafe>'),/<unsafe>/);
});
test('protocol UI shows Referee recovery conclusion with its own time',()=>{
 const html=protocolPipelineHTML({id:'abc',pipeline_mode:'protocol',protocol_pipeline:{phase:'recover',
  referee_report:{action:'retry_worker',summary:'复用已有产物 <重试>'},referee_report_at:'2026-12-02T04:00:00Z'}});
 assert.match(html,/Referee 结论/);assert.match(html,/retry_worker/);
 assert.match(html,/2026-12-02T04:00:00Z/);assert.match(html,/&lt;重试&gt;/);
});

test('review guard displays the configured cumulative threshold',()=>{
 const html=protocolPipelineHTML({pipeline_mode:'protocol',protocol_pipeline:{review_guard:[
  {task_id:'T3',stage:'review',since_arbitration:2,arbitrations:1,limits:{total:5}}
 ]}});
 assert.match(html,/2 \/ 5/);
 assert.doesNotMatch(html,/2 \/ 10/);
});
