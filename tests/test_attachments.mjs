import assert from 'node:assert/strict';
import {test,afterEach} from 'node:test';
import {attachmentInput} from '../console/static/attachments.js';
import {config} from '../console/static/core.js';

const saved={fetch:globalThis.fetch,localStorage:globalThis.localStorage,FileReader:globalThis.FileReader};
afterEach(()=>{for(const [key,value] of Object.entries(saved)){if(value===undefined)delete globalThis[key];else globalThis[key]=value;}});
function node(){const events=new Map();return {value:'',files:[],required:true,disabled:false,hidden:false,innerHTML:'',textContent:'',addEventListener(type,fn){events.set(type,fn);},async emit(type,event={}){await events.get(type)?.(event);}};}
async function harness(){
 const storage=new Map();globalThis.localStorage={getItem:key=>storage.get(key)||null,setItem:(key,value)=>storage.set(key,value),removeItem:key=>storage.delete(key)};
 globalThis.FileReader=class{readAsDataURL(file){this.result='data:text/plain;base64,'+file.content;this.onload();}};
 const requests=[];let fail='';
 globalThis.fetch=async(path,options={})=>{
  if(path==='/api/config')return {ok:true,status:200,json:async()=>({csrf_token:'test'})};
  const body=JSON.parse(options.body);requests.push(body);
  const error=body.name===fail;
  return {ok:!error,status:error?400:201,json:async()=>error?{error:'识别失败'}:{id:body.name,name:body.name,size:50,preview:'真实文字',note:''}};
 };
 await config(true);
 const input=node(),list=node(),alert=node(),textarea=node();
 const container={innerHTML:'',querySelector:s=>s==='input'?input:s==='.attachment-list'?list:alert};
 return {input,list,alert,textarea,container,requests,storage,fail(name){fail=name;}};
}
const file=name=>({name,size:50,content:'dGV4dA=='});
test('file-only submission is enabled after upload, persists across a refresh, and clears only submitted files',async()=>{
 const h=await harness(),widget=attachmentInput(h.container,h.textarea,'create');
 h.input.files=[file('first.txt')];await h.input.emit('change');
 assert.equal(h.textarea.required,false);assert.deepEqual(widget.ids(),['first.txt']);
 assert.match(h.list.innerHTML,/真实文字/);
 const next={innerHTML:'',querySelector:s=>s==='input'?node():s==='.attachment-list'?node():node()};
 const refreshed=attachmentInput(next,node(),'create');assert.deepEqual(refreshed.ids(),['first.txt']);
 h.input.files=[file('second.txt')];await h.input.emit('change');
 widget.clear(['first.txt']);assert.deepEqual(widget.ids(),['second.txt']);
});
test('a failed file keeps prior uploads and allows retry without uploading them again',async()=>{
 const h=await harness(),widget=attachmentInput(h.container,h.textarea,'direction-A');
 h.fail('broken.pdf');h.input.files=[file('good.txt'),file('broken.pdf')];await h.input.emit('change');
 assert.deepEqual(widget.ids(),['good.txt']);assert.match(h.alert.textContent,/识别失败/);assert.equal(widget.busy(),false);
 h.fail('');h.input.files=[file('broken.pdf')];await h.input.emit('change');
 assert.deepEqual(widget.ids(),['good.txt','broken.pdf']);
 assert.equal(h.requests.filter(row=>row.name==='good.txt').length,1);
});
test('switching task scopes restores each draft independently',async()=>{
 const h=await harness(),widget=attachmentInput(h.container,h.textarea,'direction-A');
 h.input.files=[file('A.txt')];await h.input.emit('change');widget.scope('direction-B');
 assert.deepEqual(widget.ids(),[]);assert.equal(h.textarea.required,true);
 h.input.files=[file('B.txt')];await h.input.emit('change');widget.scope('direction-A');
 assert.deepEqual(widget.ids(),['A.txt']);widget.scope('direction-B');assert.deepEqual(widget.ids(),['B.txt']);
});
test('oversized selections never issue upload requests',async()=>{
 const h=await harness(),widget=attachmentInput(h.container,h.textarea,'create');
 h.input.files=[{name:'large.pdf',size:11*1024*1024}];await h.input.emit('change');
 assert.equal(h.requests.length,0);assert.deepEqual(widget.ids(),[]);assert.match(h.alert.textContent,/10 MiB/);
});
