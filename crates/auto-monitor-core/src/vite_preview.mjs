// Embedded native preview runner. The selected project's installed Vite owns module conversion.
import {existsSync,readFileSync,renameSync,symlinkSync,writeFileSync} from 'node:fs';
import path from 'node:path';
const settings=JSON.parse(readFileSync(process.argv[2],'utf8'));
let server,closing=false;
function report(value){const file=settings.result;writeFileSync(file+'.tmp',JSON.stringify({...value,observed_at:Math.floor(Date.now()/1000)}),{mode:0o600});renameSync(file+'.tmp',file);}
async function close(){if(closing)return;closing=true;const timer=setTimeout(()=>process.exit(0),1500);timer.unref();try{await server?.close();}finally{process.exit(0);}}
process.stdin.resume();process.stdin.once('end',()=>void close());for(const signal of ['SIGTERM','SIGINT'])process.once(signal,()=>void close());
try{
  const modules=path.join(process.cwd(),'node_modules');
  if(!existsSync(modules))symlinkSync(settings.dependencies,modules,process.platform==='win32'?'junction':'dir');
  if(settings.backend)process.env.VITE_BASEURL=settings.backend;
  const {createServer,loadEnv}=await import('vite');
  const env=loadEnv('development',process.cwd());
  const prefix=env.VITE_APP_BASE_API||'';
  const backend=settings.backend||env.VITE_BASEURL||'';
  if(prefix&&(!prefix.startsWith('/')||prefix.startsWith('//')||/[\s?#\\]/.test(prefix)))throw new Error('VITE_APP_BASE_API 必须是本地代理路径。');
  if(prefix&&!backend){report({status:'needs_input',field:'backend',message:'请填写测试后端地址。'});await close();}
  server=await createServer({
    root:process.cwd(),mode:'development',cacheDir:settings.cache,
    plugins:[{name:'auto-monitor-preview-backend',enforce:'post',configResolved(config){
      if(prefix&&backend){const rule=config.server.proxy?.[prefix];if(!rule)throw new Error('项目开发配置缺少对应的代理规则。');config.server.proxy[prefix]={...(typeof rule==='string'?{}:rule),target:backend};}
    }}],
    server:{host:'127.0.0.1',port:0,strictPort:true,open:false,cors:false,allowedHosts:['127.0.0.1'],
      fs:{strict:true,allow:[process.cwd(),settings.dependencies,settings.cache],deny:['.env','.env.*','*.{crt,pem}','**/.git/**','**/.auto-monitor-preview-*.mjs']}},
  });
  // Vite 6 treats listen(0) as its default port. Bind the public Node server
  // directly so the OS allocates a distinct port without a reservation race.
  if(!server.httpServer)throw new Error('预览需要独立 HTTP 服务。');
  await new Promise((resolve,reject)=>{server.httpServer.once('error',reject);server.httpServer.listen(0,'127.0.0.1',()=>{server.httpServer.off('error',reject);resolve();});});
  const address=server.httpServer.address();
  if(!address||typeof address==='string'||address.address!=='127.0.0.1')throw new Error('预览没有绑定到已登记的回环地址。');
  const url=`http://127.0.0.1:${address.port}/`;
  if(prefix){
    try{const result=await fetch(url+prefix.replace(/^\//,'').replace(/\/$/,'')+'/',{method:'HEAD',redirect:'manual',signal:AbortSignal.timeout(5000)});if(result.status>=500)throw new Error('backend unavailable');}
    catch{report({status:'needs_input',field:'backend',message:'测试后端暂时无法连接，请填写可用地址后重试。'});await close();}
  }
  report({status:'ready',url});
}catch(error){console.error(error);report({status:'failed',message:'Vite 启动失败，请核对项目配置和预览日志。'});await close();}
