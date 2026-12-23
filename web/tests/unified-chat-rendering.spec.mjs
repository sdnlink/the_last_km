// Single-button acceptance; original frozen rendering assertions remain in chat-rendering.spec.mjs.
// Real Chrome and the embedded UI, with delayed transport to isolate rendering latency.
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp, mkdir, rm, writeFile} from 'node:fs/promises';
import path from 'node:path';
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE || 'playwright');

for (const width of [1100, 390]) test('incremental chat rendering at ' + width + 'px', {timeout:30000}, async t => {
  const directory = await mkdtemp('/tmp/chat-rendering-');
  const server = spawn(process.env.AUTO_MONITOR_WEB_BIN || path.resolve('target/debug/auto-monitor-web'), ['--bind','127.0.0.1:0','--data-dir',directory]);
  const url = await new Promise((resolve, reject) => {
    createInterface({input:server.stdout}).on('line', line => { if (line.startsWith('Listening on ')) resolve(line.slice(13)); });
    server.on('error', reject);
  });
  const browser = await chromium.launch({executablePath:process.env.CHROME_BIN || '/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});
  t.after(async () => { await browser.close(); server.kill(); await new Promise(resolve => server.once('exit', resolve)); await rm(directory,{recursive:true,force:true}); });
  const page = await browser.newPage({viewport:{width,height:900}});
  if (process.env.AUTO_MONITOR_UI_COVERAGE) await page.coverage.startJSCoverage({resetOnNavigation:false});
  await page.goto(url);
  const result = await page.evaluate(async () => {
    const {taskChatDialog} = await import('/supervision-ui.js');
    const pause = ms => new Promise(resolve => setTimeout(resolve,ms));
    const rows = Array.from({length:200}, (_,index) => ({id:String(index),text:'历史问题 '+index,summary:'历史结论 '+index,status:'ready'}));
    let newer = false;
    let busy = false, reads = 0, failSend = false, nextId = '', live = '开始', summary = '';
    const snapshot = () => ({revision:'r',current_revision:'r',session:'s',read_only:newer,can_continue:newer,current_revision:newer?'r2':'r',busy,sessions:[{id:'s',title:'会话'}],messages:rows});
    const transport = {
      serviceOperation:async () => ({}),
      taskOperation:async (id, action, payload) => {
        if (action === 'detail') return {workflow:{config:{reviewer:{}}}};
        if (payload.action === 'send') {
          nextId = payload.id;
          await pause(650);
          if (failSend) throw new Error('暂时发送失败');
          busy = true;
          rows.push({id:payload.id,text:payload.text,status:'analyzing',live_output:live});
        } else reads++;
        return structuredClone(snapshot());
      },
    };
    document.body.replaceChildren();
    const checkboxForm=document.createElement('form'),checkbox=document.createElement('input');checkbox.type='checkbox';checkboxForm.append(checkbox);document.body.append(checkboxForm);
    const checkboxBounds=checkbox.getBoundingClientRect();const squareCheckbox=checkboxBounds.width===14&&checkboxBounds.height===14;

    const scroll = document.createElement('div'); scroll.style.cssText = 'height:600px;overflow:auto;width:100%';
    document.body.append(scroll);
    const dialog = taskChatDialog({id:'probe',kind:'agent'},transport,()=>{},()=>{});
    dialog.workspaceHistory = scroll; dialog.openChat = () => {};
    const area = document.createElement('section'); area.className = 'task-chat-history-area';
    area.append(dialog.history); scroll.append(area); document.body.append(dialog);
    dialog.setVisible(true); await pause(80);
    const first = area.querySelector('article'), firstAnswer = first.querySelector('.chat-answer').firstChild;
    const input = dialog.querySelector('textarea'), form = dialog.querySelector('form');
    input.value = '新问题'; const started = performance.now(); form.requestSubmit();
    await pause(40);
    const humanLatency = performance.now()-started;
    const immediate = area.querySelector('article:last-child .chat-question').textContent === '新问题';
    await pause(720);
    const message = area.querySelector('article:last-child'), answer = message.querySelector('.chat-answer'), answerText = answer.firstChild;
    let removals = 0;
    const observer = new MutationObserver(records => { removals += records.reduce((count,row) => count+row.removedNodes.length,0); });
    observer.observe(area.querySelector('[data-messages]'),{childList:true});
    const outputLatencies = [];
    for (let index=0; index<4; index++) {
      live += '流式正文'+index; rows.at(-1).live_output = live;
      const changed = performance.now();
      while (answer.textContent !== live && performance.now()-changed < 800) await pause(10);
      outputLatencies.push(performance.now()-changed);
    }
    const sameAnswerText = answer.firstChild === answerText;
    newer = true; dialog.history.querySelector('[data-refresh]').click(); await pause(350);
    input.value='继续提问';input.dispatchEvent(new Event('input'));const canSendWhileBusy = !form.querySelector('[type=submit]').disabled && !form.querySelector('[type=submit]').hidden;
    rows.at(-1).activities=[{id:'shell',tool:'Shell',command:'echo <unsafe>',output:'working',status:'in_progress',exit_code:null}];
    const toolRefresh = dialog.history.querySelector('[data-refresh]'); toolRefresh.click(); await pause(350);
    const toolDetail=message.querySelector('.chat-tools details'); toolDetail.open=true;
    rows.at(-1).activities[0].status='failed';rows.at(-1).activities[0].exit_code=2;rows.at(-1).activities[0].output='HTTP 503 request id: ui-503';
    toolRefresh.click(); await pause(350);
    const realSteps=toolDetail.open && toolDetail.textContent.includes('失败') && toolDetail.textContent.includes('ui-503') && !toolDetail.querySelector('unsafe');

    scroll.scrollTop = 30;
    live += '\n'+('Task<Void, Never> 和 func \u0060continue\u0060()。'.repeat(150));
    rows.at(-1).live_output = live;
    await pause(350);
    const readingPosition = scroll.scrollTop;
    summary = '最终核实结论'; rows.at(-1).summary = summary; rows.at(-1).steps = ['完整修正步骤']; rows.at(-1).status='ready'; busy=false;
    await pause(350);
    const fullBody = answer.textContent === live+'\n\n'+summary;
    const completeSteps = message.querySelector('ol').textContent === '完整修正步骤';
    const noOverflow = scroll.scrollWidth <= scroll.clientWidth + 1;
    // A historical reply with both preview and summary keeps its full body after refresh.
    rows.at(-1).live_output = live+'\n\n'+summary;
    const refresh = dialog.history.querySelector('[data-refresh]'); refresh.click(); await pause(80);
    const deduplicated = answer.textContent === rows.at(-1).live_output;
    rows.at(-1).status='failed'; rows.at(-1).error='task_id, candidate_id, or input_revision does not match'; refresh.click(); await pause(80);
    const failedBodyKept = answer.textContent === rows.at(-1).live_output && message.querySelector('.chat-message-error').textContent.includes('请重试并按本轮 report_template 修正');
    const retained = first === area.querySelector('article') && firstAnswer === first.querySelector('.chat-answer').firstChild;
    input.value = '失败后重试'; failSend=true; form.requestSubmit(); const failedId=nextId; await pause(720);
    const rolledBack = !area.querySelector('[data-message-id="'+failedId+'"]') && input.value === '失败后重试';
    failSend=false; form.requestSubmit(); await pause(720);
    const reusedId = nextId === failedId;
    dialog.setVisible(false); const before=reads; await pause(400);
    const stopped = reads === before;
    observer.disconnect();
    return {squareCheckbox,canSendWhileBusy,realSteps,immediate,humanLatency,retained,sameAnswerText,removals:removals-1,outputLatencies,readingPosition,fullBody,completeSteps,noOverflow,deduplicated,failedBodyKept,rolledBack,reusedId,stopped};
  });
  console.log(JSON.stringify({width,...result}));
  for (const name of ['squareCheckbox','canSendWhileBusy','realSteps','immediate','retained','sameAnswerText','fullBody','completeSteps','noOverflow','deduplicated','failedBodyKept','rolledBack','reusedId','stopped']) assert.equal(result[name],true,name);
  assert.ok(result.humanLatency < 150);
  assert.ok(Math.max(...result.outputLatencies) < 500);
  assert.equal(result.readingPosition,30);
  assert.equal(result.removals,0);
  if (process.env.AUTO_MONITOR_UI_SCREENSHOTS) { await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true}); await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'smooth-chat-'+width+'.png')}); }
  if (process.env.AUTO_MONITOR_UI_COVERAGE) { await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true}); await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,'chat-rendering-'+width+'.json'),JSON.stringify(await page.coverage.stopJSCoverage())); }
});
