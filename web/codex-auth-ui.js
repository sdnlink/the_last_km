// Saved Codex account operations; drafts are never silently applied to a login/test.
export function codexAuthPanel(transport, getDraft, isDirty, isLoading) {
  const panel=document.createElement('fieldset'),legend=document.createElement('legend'),status=document.createElement('p'),output=document.createElement('pre'),actions=document.createElement('div');
  panel.className='codex-auth-panel';legend.textContent='Codex 授权与连接';status.setAttribute('role','status');output.setAttribute('data-user-content','');output.hidden=true;actions.className='codex-auth-actions';
  const shared=document.createElement('p');shared.textContent='退出会同时清除本机 Codex CLI 的共享登录。';panel.append(shared);
  const buttons=new Map();let serial=0,timer=null,busy=false,active=false;
  for(const [action,label] of [['agents-auth-status','刷新授权状态'],['agents-login','登录 Codex'],['agents-logout','退出 Codex 登录'],['agents-test','测试连接（可能产生费用）'],['agents-auth-cancel','取消操作']]){
    const button=document.createElement('button');button.type='button';button.textContent=label;button.addEventListener('click',()=>void run(action));buttons.set(action,button);actions.append(button);
  }
  panel.append(legend,status,output,actions);
  function controls(){const draft=getDraft(),dirty=isDirty(),local=draft?.values['auth-mode']==='existing';legend.textContent=local?'本机 Codex CLI 登录':'API 接口连接';shared.hidden=draft?.values['auth-mode']!=='existing';for(const [action,button] of buttons){if(action==='agents-auth-status')button.textContent=local?'刷新授权状态':'查看 API Key 状态';button.disabled=busy||isLoading()||!draft||(action==='agents-auth-cancel'?!active:active||dirty);button.hidden=(action==='agents-test'&&local)||(['agents-login','agents-logout'].includes(action)&&draft?.values['auth-mode']!=='existing')||(action==='agents-auth-cancel'&&!active);}}
  function show(job){active=job?.status==='running';const stale=job&&job.revision!==getDraft()?.revision;status.textContent=stale&&!active?(getDraft()?.values['auth-mode']==='existing'?'配置已更新，请刷新登录状态':'配置已更新，请重新测试连接'):(stale?'上一次配置的操作仍在进行：':'')+(job?.message||(getDraft()?.values['auth-mode']==='existing'?'沿用 CLI 现有登录；可刷新登录状态':'API 配置尚未测试连接'));output.textContent=stale&&!active?'':job?.output||'';output.hidden=!output.textContent;controls();}
  async function poll(ticket,id){clearTimeout(timer);try{const result=await transport.serviceOperation('agents-auth-job',{provider:'codex'});if(ticket!==serial||getDraft()?.id!==id)return;show(result.job);if(active)timer=setTimeout(()=>void poll(ticket,id),1000);}catch(error){if(ticket!==serial)return;status.textContent='读取 Codex 操作状态失败：'+error.message;timer=setTimeout(()=>void poll(ticket,id),3000);}}
  async function run(action){const draft=getDraft();if(!draft||draft.id!=='codex'||busy)return;if(action!=='agents-auth-cancel'&&isDirty()){status.textContent='请先保存或重新读取配置后操作';return;}
    const ticket=++serial;clearTimeout(timer);busy=true;controls();output.textContent='';output.hidden=true;status.textContent='正在处理…';
    try{const result=await transport.serviceOperation(action,{provider:'codex',revision:draft.revision});if(ticket!==serial)return;
      if(action==='agents-auth-status'){status.textContent=result.mode==='api_key'?(result.api_key_set?'API Key 已保存；使用测试连接验证接口':'API Key 尚未保存，请填写后保存'):result.message;}
      else if(action==='agents-auth-cancel'){status.textContent='已请求取消';}
      else show(result);
      if(action!=='agents-auth-status')void poll(ticket,draft.id);
    }catch(error){if(ticket===serial)status.textContent=error.message||String(error);}finally{if(ticket===serial){busy=false;controls();}}
  }
  return {panel,update(){const draft=getDraft();panel.hidden=draft?.id!=='codex';controls();},select(){serial++;clearTimeout(timer);busy=false;active=false;show(null);output.textContent='';panel.hidden=getDraft()?.id!=='codex';if(!panel.hidden)void poll(serial,'codex');},close(){serial++;clearTimeout(timer);busy=false;active=false;output.textContent='';}};
}
