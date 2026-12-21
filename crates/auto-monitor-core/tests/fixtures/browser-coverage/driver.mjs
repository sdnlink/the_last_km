import {writeSync} from 'node:fs';
import {mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE || 'playwright');
const [browserBinary,...files]=process.argv.slice(2);
const temporary=await mkdtemp(process.platform==='linux' ? '/tmp/am-fixture-' : join(tmpdir(),'chrome-'));
Object.assign(process.env,{TMPDIR:temporary,TMP:temporary,TEMP:temporary,XDG_CONFIG_HOME:temporary});
const samples=[];
let browser;
try {
  browser=await chromium.launch({executablePath:browserBinary,headless:true,args:['--no-sandbox']});
  for(const file of files) {
    const test=await import(file);
    samples.push(...await test.run(browser));
  }
} finally {
  try { await browser?.close(); } finally { await rm(temporary,{recursive:true,force:true}); }
}
writeSync(1,JSON.stringify(samples));
