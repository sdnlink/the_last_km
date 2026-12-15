// Controlled CLI used by HTTP and Tauri acceptance. Never contacts a model service.
const fs=require('node:fs'),path=require('node:path');
const root=path.dirname(process.cwd()),args=process.argv.slice(2);
const mode=()=>fs.readFileSync(path.join(root,'mode'),'utf8');
if(args[0]==='login'&&args[1]==='status'){
 console.log('private-account-details');
 process.exit(fs.existsSync(path.join(root,'auth-state'))?0:mode()==='missing'||mode()==='native'?1:0);
}
if(args[0]==='login'){
 console.log('Open https://auth.openai.com/codex/device and enter ABCD-1234');
 const started=Date.now(),timer=setInterval(()=>{if(fs.existsSync(path.join(root,'finish'))||(mode()==='native'&&Date.now()-started>1500)){clearInterval(timer);fs.writeFileSync(path.join(root,'auth-state'),'present');process.exit(0);}},30);
}else if(args[0]==='logout'){
 fs.rmSync(path.join(root,'auth-state'),{force:true});process.exit(0);
}else if(args[0]==='exec'){
 if(process.env.OPENAI_API_KEY!==(args.includes('rotated-model-z')?'synthetic-ui-key-new':'synthetic-ui-key')||!args.includes('model_provider="auto_monitor"')||!args.includes('--ignore-user-config'))process.exit(2);
 if(mode()==='503'){console.log(JSON.stringify({type:'error',message:'Reconnecting... 1/5 unexpected status 503 Service Unavailable'}));console.log(JSON.stringify({type:'turn.failed',error:{message:'HTTP 503 Service Unavailable final response, url: http://gateway.local/'+('x'.repeat(900))+' synthetic-ui-key'}}));process.exit(1);}
 console.log(JSON.stringify({type:'item.completed',item:{type:'agent_message',text:'OK'}}));
 if(mode()==='fail')process.exit(1);
 console.log(JSON.stringify({type:'turn.completed'}));
}else if(args.includes('--version'))console.log('codex-peer 1.0');
else console.log('[]');
