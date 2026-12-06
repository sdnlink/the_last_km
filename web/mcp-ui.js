export function mcpPanel(transport) {
  const panel=document.createElement('details');panel.className='mcp-settings';
  const summary=document.createElement('summary');summary.textContent='MCP 模型工具';panel.append(summary);
  const form=document.createElement('form');form.setAttribute('aria-label','MCP 服务');
  const fields={};
  function field(name,title,type='text',options=[]){const label=document.createElement('label');label.textContent=title;const input=document.createElement(type==='select'?'select':type==='textarea'?'textarea':'input');input.name=name;input.setAttribute('aria-label',title);if(!['select','textarea'].includes(type))input.type=type;if(type==='select')for(const [value,text] of options){const option=document.createElement('option');option.value=value;option.textContent=text;input.append(option);}label.append(input);form.append(label);fields[name]=input;return input;}
  field('server','已保存服务','select');field('id','服务编号');
  field('transport','MCP 连接方式','select',[['stdio','本机程序（stdio）'],['http','服务地址（Streamable HTTP）']]);
  field('program','MCP 程序绝对路径');field('args','启动参数（JSON 数组）','textarea');field('cwd','MCP 工作目录');
  field('headers','请求头（JSON 对象，留空保留）','password').autocomplete='off';
  field('endpoint','MCP 服务地址','url');field('token','MCP Bearer Token','password').autocomplete='off';
  const clear=field('clear-token','清除已保存令牌','checkbox');clear.closest('label').className='checkbox-row';
  field('environment','环境变量（JSON 对象，留空保留）','password').autocomplete='off';
  const timeout=field('timeout','MCP 超时（秒）','number');timeout.min='1';timeout.max='1800';
  const actions=document.createElement('div');actions.className='form-actions';form.append(actions);
  const buttons={};for(const [id,title] of [['reload','重新读取 MCP'],['save','保存 MCP'],['delete','删除 MCP'],['tools','发现工具']]){const button=document.createElement('button');button.type='button';button.textContent=title;button.addEventListener('click',()=>void action(id));actions.append(button);buttons[id]=button;}
  const tool=field('tool','MCP 工具','select'),argumentsField=field('arguments','工具参数（JSON 对象）','textarea');argumentsField.value='{}';
  const call=document.createElement('button');call.type='button';call.textContent='调用工具';call.addEventListener('click',()=>void action('call'));form.append(call);buttons.call=call;
  const result=document.createElement('pre');result.setAttribute('role','status');result.setAttribute('aria-label','MCP 调用结果');
  const error=document.createElement('p');error.setAttribute('role','alert');error.hidden=true;
  const schema=document.createElement('pre');schema.setAttribute('aria-label','MCP 工具定义');
  form.append(schema,error,result);panel.append(form);
  let servers=[],newRevision='',current=null,busy=false,ready=false,tools=[];
  const value=name=>fields[name].value;
  function controls(){for(const element of form.querySelectorAll('input,textarea,select,button'))element.disabled=busy||!ready;buttons.reload.disabled=busy;buttons.delete.disabled=busy||!current;buttons.tools.disabled=busy||!current;call.disabled=busy||!current||!tool.value;fields.id.readOnly=Boolean(current);for(const name of ['program','args','cwd','environment'])fields[name].closest('label').hidden=value('transport')!=='stdio';for(const name of ['endpoint','token','clear-token','headers'])fields[name].closest('label').hidden=value('transport')!=='http';clear.closest('label').hidden=value('transport')!=='http'||!current?.token_set;}
  function fill(row){current=row;const p=row?.profile||{};fields.id.value=row?.id||'';fields.transport.value=p.transport||'stdio';fields.program.value=p.program||'';fields.args.value=row?'':'[]';fields.args.placeholder=row?.args_count?`已保存 ${row.args_count} 个参数，留空保留`:'';fields.cwd.value=p.cwd||'';fields.endpoint.value=p.endpoint||'';fields.timeout.value=p.timeout_seconds||120;fields.token.value='';fields.token.placeholder=row?.token_set?'已保存，留空保留':'';clear.checked=false;fields.headers.value='';fields.headers.placeholder=row?.header_names?.length?`已保存：${row.header_names.join('、')}`:'';fields.environment.value='';fields.environment.placeholder=row?.environment_keys?.length?`已保存：${row.environment_keys.join('、')}`:'';tools=[];tool.replaceChildren();schema.textContent='';result.textContent='';error.hidden=true;controls();}
  async function refresh(selected=value('server')){const saved=await transport.serviceOperation('mcp-settings',{});servers=saved.servers;newRevision=saved.new_revision;ready=true;fields.server.replaceChildren();for(const [id,text] of [['','新建服务'],...servers.map(row=>[row.id,row.id])]){const option=document.createElement('option');option.value=id;option.textContent=text;fields.server.append(option);}fields.server.value=servers.some(row=>row.id===selected)?selected:'';fill(servers.find(row=>row.id===value('server'))||null);}
  function object(text,title){const value=JSON.parse(text);if(!value||Array.isArray(value)||typeof value!=='object')throw new Error(`${title}须为 JSON 对象`);return value;}
  async function action(name){if(busy)return;busy=true;controls();error.hidden=true;result.textContent='';try{
    if(name==='reload'){await refresh();return;}
    if(name==='save'){
      const id=value('id').trim(),profile={transport:value('transport'),timeout_seconds:Number(value('timeout'))};
      if(profile.transport==='stdio'){Object.assign(profile,{program:value('program').trim(),cwd:value('cwd').trim()});if(value('args').trim())profile.args=JSON.parse(value('args'));else if(!current)profile.args=[];if(value('environment').trim())profile.environment=object(value('environment'),'环境变量');}
      else{profile.endpoint=value('endpoint').trim();if(value('token'))profile.token=value('token');if(value('headers').trim())profile.headers=object(value('headers'),'请求头');}
      await transport.serviceOperation('mcp-save',{id,profile,revision:current?.revision||newRevision,clear_token:clear.checked});fields.token.value='';fields.environment.value='';fields.headers.value='';await refresh(id);result.textContent='MCP 服务已保存';
    }else if(name==='delete'){await transport.serviceOperation('mcp-delete',{id:current.id,revision:current.revision});await refresh('');result.textContent='MCP 服务已删除';}
    else if(name==='tools'){
      const response=await transport.serviceOperation('mcp-tools',{server:current.id});tools=response.tools;tool.replaceChildren(...tools.map(row=>{const option=document.createElement('option');option.value=option.textContent=row.name;return option;}));showSchema();result.textContent=`已发现 ${tools.length} 个工具`;
    }else if(name==='call'){
      const response=await transport.serviceOperation('mcp-call',{server:current.id,tool:tool.value,arguments:object(value('arguments'),'工具参数')});result.textContent=JSON.stringify(response,null,2);if(response.isError)throw new Error('MCP 工具执行失败，结果已保留');
    }
  }catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;}finally{busy=false;controls();}}
  function showSchema(){const selected=tools.find(row=>row.name===tool.value);schema.textContent=selected?JSON.stringify(selected.inputSchema,null,2):'';controls();}
  fields.server.addEventListener('change',()=>fill(servers.find(row=>row.id===value('server'))||null));fields.transport.addEventListener('change',controls);tool.addEventListener('change',showSchema);
  const imports=mcpImportPanel(transport,async id=>{await refresh(id);});panel.insertBefore(imports.panel,form);
  panel.addEventListener('toggle',()=>{if(panel.open){void action('reload');imports.discover();}});form.addEventListener('submit',event=>{event.preventDefault();void action('save');});fill(null);
  return panel;
}

function mcpImportPanel(transport,imported){
 const panel=document.createElement('details'),summary=document.createElement('summary');summary.textContent='从 CC Switch / 客户端导入';panel.append(summary);
 const form=document.createElement('form');form.setAttribute('aria-label','MCP 配置导入');panel.append(form);
 function input(title,type='input'){const label=document.createElement('label');label.textContent=title;const element=document.createElement(type);element.setAttribute('aria-label',title);label.append(element);form.append(label);return element;}
 const file=input('配置文件路径（可选）'),text=input('粘贴 CC Switch / JSON / TOML 配置','textarea'),list=input('发现的 MCP 服务','select'),id=input('导入服务编号');text.autocomplete='off';
 const actions=document.createElement('div');actions.className='form-actions';form.append(actions);
 const buttons={};for(const [name,title]of[['scan','自动识别 MCP'],['paste','识别粘贴配置'],['import','导入 MCP']]){const button=document.createElement('button');button.type='button';button.textContent=title;actions.append(button);buttons[name]=button;button.addEventListener('click',()=>void action(name));}
 const result=document.createElement('p');result.setAttribute('role','status');const error=document.createElement('p');error.setAttribute('role','alert');error.hidden=true;form.append(result,error);
 let busy=false,source={},rows=[],scanned=false;
 function controls(){for(const element of form.querySelectorAll('input,textarea,select,button'))element.disabled=busy;const row=rows.find(row=>row.key===list.value);buttons.import.disabled=busy||!row?.ready||!id.value.trim();}
 function choose(){const row=rows.find(row=>row.key===list.value);id.value=row?.id||'';error.hidden=!row?.error;error.textContent=row?.error||'';controls();}
 async function action(name){if(busy)return;busy=true;controls();error.hidden=true;result.textContent='';try{
   if(name==='import'){const row=rows.find(row=>row.key===list.value);await transport.serviceOperation('mcp-import',{...source,key:row.key,source_revision:row.source_revision,id:id.value.trim()});await imported(id.value.trim());text.value='';rows=rows.filter(candidate=>candidate.key!==row.key);for(const option of [...list.options])if(option.value===row.key)option.remove();choose();if(!rows.length)source={};result.textContent='MCP 已导入';}
   else{
     if(name==='paste'){if(!text.value.trim())throw new Error('请粘贴 MCP 配置');source={text:text.value};text.value='';}
     else source=file.value.trim()?{path:file.value.trim()}:{};
     const response=await transport.serviceOperation('mcp-discover',source);scanned=true;rows=response.candidates;
     list.replaceChildren(...rows.map(row=>{const option=document.createElement('option');option.value=row.key;option.textContent=`${row.source_id} · ${row.source}${row.exists?' · 已存在':row.disabled?' · 来源已停用':''}${row.ready?'':' · 需要调整'}`;return option;}));choose();
     result.textContent=rows.length?`识别到 ${rows.length} 个 MCP 服务`:'未发现 MCP 服务，可粘贴配置或指定文件';
     if(response.errors.length){error.textContent=response.errors.map(row=>`${row.source}：${row.error}`).join('\n');error.hidden=false;}
   }
 }catch(reason){error.textContent=reason.message||String(reason);error.hidden=false;}finally{busy=false;controls();}}
 list.addEventListener('change',choose);id.addEventListener('input',controls);form.addEventListener('submit',event=>event.preventDefault());controls();
 return {panel,discover(){if(!scanned&&!busy)void action('scan');}};
}
