// Feature-gated acceptance in the actual Tauri WebView; only controlled local CLI.
(async()=>{
 const observations=[],pause=ms=>new Promise(r=>setTimeout(r,ms));
 const wait=async(fn,label)=>{const until=Date.now()+20000;while(Date.now()<until){if(await fn()){observations.push(label);return;}await pause(50);}throw Error(label);};
 const button=text=>[...document.querySelectorAll('#settings-dialog button')].find(b=>b.textContent===text&&!b.disabled);
 const fill=(name,value)=>{const field=document.querySelector(`#settings-form [name="${name}"]`);field.value=value;field.dispatchEvent(new Event(field.tagName==='SELECT'?'change':'input',{bubbles:true}));};
 try{
  await wait(()=>document.querySelector('#agent-settings')&&!document.querySelector('.loading'),'应用初始化');document.querySelector('#agent-settings').click();
  await wait(()=>button('刷新授权状态'),'Codex 授权入口');if(!document.querySelector('.codex-auth-panel legend').textContent.includes('本机 Codex CLI 登录'))throw Error('本机 CLI 接入方式未标明');if(document.querySelector('#settings-form [name="api-key"]').closest('label').getClientRects().length)throw Error('本机 CLI 模式仍显示 API Key');button('刷新授权状态').click();
  await wait(()=>document.querySelector('#settings-dialog').textContent.includes('未确认登录凭据'),'未登录状态');
  await wait(()=>button('登录 Codex'),'登录可操作');button('登录 Codex').click();
  await wait(()=>[...document.querySelectorAll('#settings-dialog pre')].some(p=>p.textContent.includes('ABCD-1234')),'设备码显示');button('取消操作').click();
  await wait(()=>document.querySelector('#settings-dialog').textContent.includes('已取消'),'取消登录');
  await wait(()=>button('登录 Codex'),'重试登录可操作');button('登录 Codex').click();
  await wait(()=>document.querySelector('#settings-dialog').textContent.includes('登录完成'),'登录完成');
  await wait(()=>button('退出 Codex 登录'),'退出可操作');button('退出 Codex 登录').click();
  await wait(()=>document.querySelector('#settings-dialog').textContent.includes('已退出登录'),'退出完成');
  fill('auth-mode','api_key');fill('api-key','synthetic-ui-key');fill('model','saved-model');fill('endpoint',config.gatewayEndpoint||'https://gateway.example/v1');button('保存').click();
  await wait(()=>document.querySelector('#provider-result').textContent.includes('配置已保存'),'接口设置保存');
  const models=()=>document.querySelector('select[aria-label="可用模型"]');await wait(()=>models()&&[...models().options].some(o=>o.value==='native-model-a'),'网关模型目录');models().value='native-model-a';models().dispatchEvent(new Event('change',{bubbles:true}));button('保存').click();await wait(()=>!document.querySelector('#settings-form [name="model"]').disabled&&document.querySelector('#settings-form [name="model"]').value==='native-model-a','网关模型保存');
  await wait(()=>button('测试连接（可能产生费用）'),'连接测试可操作');if(!document.querySelector('.codex-auth-panel legend').textContent.includes('API 接口连接'))throw Error('API 接入方式未标明');button('测试连接（可能产生费用）').click();
  await wait(()=>document.querySelector('#settings-dialog').textContent.includes('模型连接测试成功'),'模型完成回复');
  fill('api-key','synthetic-ui-key-new');button('保存').click();await wait(()=>models()&&models().options.length===2&&models().options[1].value==='rotated-model-z','更换 Key 后替换旧模型');await wait(()=>document.querySelector('.model-catalog-status')?.textContent.includes('当前密钥的模型目录不包含此模型'),'旧模型需重新选择');models().value='rotated-model-z';models().dispatchEvent(new Event('change',{bubbles:true}));button('保存').click();await wait(()=>button('测试连接（可能产生费用）')&&document.querySelector('#settings-form [name="model"]').value==='rotated-model-z','新 Key 模型保存');button('测试连接（可能产生费用）').click();await wait(()=>document.querySelector('#settings-dialog').textContent.includes('模型连接测试成功'),'新 Key 模型连接');
  const text=document.querySelector('#settings-dialog').textContent;if(text.includes('synthetic-ui-key')||text.includes('private-account-details'))throw Error('凭据或账户详情泄露');
  button('关闭').click();document.querySelector('#create-task').click();const create=document.querySelector('#create-form'),kind=create.querySelector('[name="task-kind"]');kind.value='agent';kind.dispatchEvent(new Event('change',{bubbles:true}));
  await wait(()=>create.querySelector('[data-role-model="worker"]')?.options.length===2,'角色模型目录');const roleModels=create.querySelector('[data-role-model="worker"]');roleModels.value='rotated-model-z';roleModels.dispatchEvent(new Event('change',{bubbles:true}));const efforts=[...create.querySelector('[name="worker-effort"]').options].map(o=>o.value);if(JSON.stringify(efforts)!==JSON.stringify(['','medium','high']))throw Error('角色推理强度未使用 API 模型能力');observations.push('角色推理强度能力');
  const modelRefresh=[...create.querySelectorAll('button')].find(b=>b.textContent==='刷新模型与推理强度');modelRefresh.click();await wait(()=>[...create.querySelectorAll('[role="status"]')].some(n=>n.textContent==='模型目录已更新'),'角色模型手动刷新');
  await window.__TAURI__.core.invoke('acceptance_report',{result:{passed:true,observations}});
 }catch(error){await window.__TAURI__.core.invoke('acceptance_report',{result:{passed:false,observations,error:String(error)}});}
})();
