import {mkdir,writeFile,access} from 'node:fs/promises';
import path from 'node:path';
await mkdir('artifacts',{recursive:true});
const browser=path.resolve('target/browser-runtime/browser');await access(path.join(browser,'manifest.json'));
// All package formats use the same committed Auto Monitor icon assets.
const config={bundle:{active:true,resources:{[browser+'/']:'browser/'},...(process.platform==='win32'?{windows:{nsis:{installMode:'currentUser',installerIcon:'icons/icon.ico'}}}:{})}};
await writeFile('artifacts/package-config.json',JSON.stringify(config,null,2));
