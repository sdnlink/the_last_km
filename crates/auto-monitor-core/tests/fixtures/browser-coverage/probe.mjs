import assert from 'node:assert/strict';
import {readFile,writeFile} from 'node:fs/promises';
import http from 'node:http';
import {once} from 'node:events';
export async function run(browser) {
  await assert.rejects(writeFile('browser-source-must-remain-readonly','bad'));
  const server=http.createServer(async (req,res)=>{
    if(req.url==='/app.js'){
      res.setHeader('content-type','text/javascript; charset=utf-8');
      res.end(await readFile('app.js'));
    } else {
      res.setHeader('content-type','text/html; charset=utf-8');
      res.end('<button id="run">run</button><output id="output"></output><script src="/app.js"></script>');
    }
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const page=await browser.newPage();
  try {
    await page.coverage.startJSCoverage();
    await page.goto('http://127.0.0.1:'+server.address().port);
    await page.getByRole('button',{name:'run'}).click();
    assert.equal(await page.locator('#output').innerText(),'结果😀');
    return (await page.coverage.stopJSCoverage())
      .filter(script=>new URL(script.url).pathname==='/app.js')
      .map(script=>({path:'app.js',source:script.source,ranges:script.functions.flatMap(fn=>fn.ranges)}));
  } finally {
    await page.close();
    server.close();
  }
}
