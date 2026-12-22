import test from 'node:test';
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {readFile,mkdir,writeFile} from 'node:fs/promises';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');

test('恢复选项使用固定菜单并绑定等待与单次授权',{timeout:30000},async t=>{
  const server=createServer(async(request,response)=>{
    try{response.setHeader('content-type',request.url.endsWith('.js')?'text/javascript':'text/html');response.end(request.url==='/'?'<main></main>':await readFile(new URL('../'+request.url.slice(1),import.meta.url)));}
    catch{response.statusCode=404;response.end();}
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));t.after(()=>server.close());
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());
  const page=await browser.newPage();await page.coverage.startJSCoverage();await page.goto(`http://127.0.0.1:${server.address().port}`);
  const result=await page.evaluate(async()=>{
    const {taskMonitorPanel}=await import('/supervision-ui.js');
    const calls=[],menus=[];let mode='ok',grantCalls=0;
    const actions=['open_execution_settings','open_roles','open_resources','view_evidence','resume_wait','grant_attempt','keep_waiting','unknown'];
    let diagnosis={status:'ready',recovery:{revision:'current'},recovery_options:{version:1,options:actions.map(action=>({id:action,label:action,owner:'用户',stage:'环境准备',instructions:'准备环境',verification:'真实回执',resume_condition:'通过检查',action}))}};
    const transport={taskOperation:async(id,action,payload)=>{
      calls.push({action,payload});
      if(action==='supervision')return {};
      if(action==='monitor-diagnosis')return structuredClone(diagnosis);
      if(action==='recovery-status'){if(mode==='read-error')throw Error('读取失败');return {can_grant:mode!=='unavailable',revision:mode==='stale'?'old':'current'};}
      if(action==='grant-attempt'){grantCalls++;if(mode==='submit-error')throw Error('提交失败');return {}; }
      return {};
    }};
    const panel=taskMonitorPanel({id:'test',kind:'agent',status:'Failed',workflow:{calls:1,error:'环境受阻'}},transport);
    panel.addEventListener('open-recovery-setting',event=>menus.push(event.detail));document.querySelector('main').append(panel);panel.open=true;
    const settle=()=>new Promise(resolve=>setTimeout(resolve,30));await settle();
    const click=async action=>{[...panel.querySelectorAll('.recovery-options button')].find(button=>button.textContent===action).click();await settle();};
    for(const action of actions.filter(action=>action!=='grant_attempt'))await click(action);
    for(const value of ['read-error','unavailable','stale']){mode=value;await click('grant_attempt');if(panel.querySelector('[data-grant-form]'))throw Error('失败后残留授权表单');}
    mode='ok';await click('grant_attempt');await click('grant_attempt');
    if(panel.querySelectorAll('[data-grant-form]').length!==1)throw Error('授权表单重复');
    const form=panel.querySelector('[data-grant-form]');form.querySelector('textarea').value='环境已准备';mode='submit-error';form.requestSubmit();await settle();
    if(!panel.querySelector('[data-grant-form]')||!panel.textContent.includes('提交失败'))throw Error('失败不能重试');
    mode='ok';form.requestSubmit();await settle();
    if(panel.querySelector('[data-grant-form]'))throw Error('成功后表单未关闭');
    diagnosis.recovery=null;diagnosis.status='failed';
    panel.querySelector('[data-analyze]').click();await settle();await click('resume_wait');
    if(!panel.textContent.includes('请重新生成恢复建议'))throw Error('缺少版本仍恢复');
    diagnosis.needs_referee=true;panel.querySelector('[data-analyze]').click();await settle();
    await click('配置 Referee');
    return {menus,calls,grantCalls};
  });
  assert.deepEqual(result.menus,['runtime','roles','runtime','roles']);
  assert.equal(result.grantCalls,2);
  assert.deepEqual(result.calls.find(call=>call.action==='resume-wait').payload,{recovery_revision:'current'});
  const grants=result.calls.filter(call=>call.action==='grant-attempt');assert.deepEqual(grants[0].payload,grants[1].payload);
  if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(process.env.AUTO_MONITOR_UI_COVERAGE+'/recovery-options.json',JSON.stringify(await page.coverage.stopJSCoverage()));}
});
