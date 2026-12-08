import {mkdir,writeFile} from 'node:fs/promises';
await mkdir('artifacts',{recursive:true});
// All package formats use the same committed Auto Monitor icon assets.
const config={bundle:{active:true,...(process.platform==='win32'?{windows:{nsis:{installMode:'currentUser',installerIcon:'icons/icon.ico'}}}:{})}};
await writeFile('artifacts/package-config.json',JSON.stringify(config,null,2));
