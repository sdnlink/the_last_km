import assert from 'node:assert/strict';
import {test} from 'node:test';
import {protocolPipelineHTML} from '../console/static/protocol-pipeline.js';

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
