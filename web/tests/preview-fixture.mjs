// A real project page. The message hook lets the native acceptance harness exercise
// this cross-origin frame without adding a bridge to the application or its users' pages.
export const previewFixture=`<!doctype html><html><meta charset="utf-8"><body style="margin:20px;font:18px sans-serif"><label>Name <input aria-label="Name"></label><button>Apply</button><output style="display:block;margin-top:20px">Ready</output><script>
const input=document.querySelector('input'),button=document.querySelector('button'),output=document.querySelector('output');button.onclick=()=>output.textContent='Hello '+input.value;
addEventListener('message',event=>{if(event.source!==parent||event.data?.type!=='native-preview-input')return;input.value=event.data.text;button.click();event.source.postMessage({type:'native-preview-result',text:output.textContent,nativeBridge:typeof window.__TAURI__!=='undefined'},event.origin);});
</script></body></html>`;
