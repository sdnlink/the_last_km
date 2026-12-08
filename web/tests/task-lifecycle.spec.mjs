import {openExecutionLogs} from "./form-options.mjs";
// Run with PLAYWRIGHT_MODULE pointing at playwright or playwright-core.
// Uses an actual Rust HTTP server and real subprocesses; no model access.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtemp, mkdir, writeFile, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

const playwright = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const binary = process.env.AUTO_MONITOR_WEB_BIN || path.resolve(`target/debug/auto-monitor-web${process.platform === "win32" ? ".exe" : ""}`);

async function server(dataDir) {
  const child = spawn(binary, ["--bind", "127.0.0.1:0", "--data-dir", dataDir], { stdio: ["ignore", "pipe", "pipe"] });
  let errors = "";
  child.stderr.on("data", (chunk) => { errors += chunk; });
  const ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`server timeout: ${errors}`)), 15000);
    child.on("error", (error) => { clearTimeout(timer); reject(error); });
    child.on("exit", (code) => { clearTimeout(timer); reject(new Error(`server exited ${code}: ${errors}`)); });
    createInterface({ input: child.stdout }).on("line", (line) => {
      if (line.startsWith("Listening on ")) { clearTimeout(timer); resolve(line.slice(13)); }
    });
  });
  return { url: await ready, stop: async () => {
    if (child.exitCode !== null || child.signalCode !== null) return;
    const done = new Promise((resolve) => child.once("exit", resolve));
    child.kill(); await done;
  } };
}

for (const viewport of [{ width: 1100, height: 800 }, { width: 390, height: 844 }]) {
  test(`create, pause, reload, resume and restart at ${viewport.width}px`, { timeout: 60000 }, async () => {
    const root = await mkdtemp(path.join(tmpdir(), "auto-monitor-browser-"));
    const work = path.join(root, "工作目录");
    await mkdir(work);
    let running;
    let browser;
    try {
      running = await server(path.join(root, "data"));
      browser = await playwright.chromium.launch({ headless: true, ...(process.env.CHROME_BIN ? { executablePath: process.env.CHROME_BIN } : {}) });
      const page = await browser.newPage({ viewport });
      const errors = [];
      page.on("pageerror", (error) => errors.push(String(error)));
      await page.goto(running.url);
      await page.getByRole("button", { name: "新建任务", exact: true }).waitFor();
      await page.keyboard.press("Control+k");
      await page.getByRole("dialog", { name: "新建开发任务", exact: true }).waitFor();
      await page.getByRole("button", { name: "取消", exact: true }).click();
      await page.getByRole("button", { name: "新建任务", exact: true }).click();
      await page.locator('[name="task-kind"]').selectOption("command");
      await page.getByLabel("任务名称", { exact: true }).fill("迁移回归");
      const first = page.getByRole("group").nth(0);
      await first.getByLabel("模块名称", { exact: true }).fill("第一步");
      await first.getByLabel("可执行文件绝对路径").fill(process.execPath);
      await first.getByLabel("工作目录绝对路径").fill(work);
      await first.getByLabel("参数（JSON 数组）").fill(JSON.stringify(["-e", 'const fs=require("fs");fs.appendFileSync("calls","one\\n");console.log("中文输出"+"日志行".repeat(1000));console.error("错误流");setTimeout(()=>process.exit(99),15000).unref();const t=setInterval(()=>{if(fs.existsSync("release")){clearInterval(t)}},50);']));
      await page.getByRole("button", { name: "添加模块", exact: true }).click();
      const second = page.getByRole("group").nth(1);
      await second.getByLabel("模块名称", { exact: true }).fill("第二步");
      await second.getByLabel("可执行文件绝对路径").fill(process.execPath);
      await second.getByLabel("工作目录绝对路径").fill(work);
      await second.getByLabel("参数（JSON 数组）").fill(JSON.stringify(["-e", 'require("fs").appendFileSync("calls","two\\n");console.log("交付结果");']));
      await page.getByRole("button", { name: "创建", exact: true }).click();
      await page.getByRole("button", { name: "运行任务", exact: true }).click();
      await openExecutionLogs(page);
      const firstPanel = page.getByRole("region", { name: "第一步", exact: true });
      await page.waitForFunction(() => document.querySelector('[data-module-id="module-1"] .stdout')?.textContent.includes("中文输出"));
      // stdout 和 stderr 独立到达，分别等待对应输出后再核对断言。
      await page.waitForFunction(() => document.querySelector('[data-module-id="module-1"] .stderr')?.textContent.includes("错误流"));
      assert.match(await firstPanel.getByLabel("stderr", { exact: true }).textContent(), /错误流/);
      await page.waitForFunction(() => document.querySelector('.execution-raw-body')?.scrollTop > 0);
      const follow = page.getByRole("button", { name: "原始日志与审查：跟随最新", exact: true });
      if (await follow.getAttribute("aria-pressed") === "true") await follow.click();
      assert.equal(await firstPanel.getByRole("checkbox", { name: "跟随输出", exact: true }).isChecked(), false);
      await page.locator(".execution-raw-body").evaluate((node) => { node.scrollTop = 0; });
      await page.getByRole("button", { name: "在模块结束后暂停", exact: true }).click();
      await writeFile(path.join(work, "release"), "");
      await page.getByLabel("已暂停", { exact: true }).first().waitFor();
      assert.equal(await page.locator(".execution-raw-body").evaluate((node) => node.scrollTop), 0);
      assert.equal(await readFile(path.join(work, "calls"), "utf8"), "one\n");
      await page.reload();
      await page.getByRole("button", { name: "恢复任务", exact: true }).waitFor();
      await page.waitForFunction(() => document.querySelector('[data-module-id="module-1"] .stdout')?.textContent.includes("中文输出"));
      if(viewport.width===1100) await writeFile(path.join(root,"data/native-control/task-1.json"),JSON.stringify({action:"continue"}));
      else await page.getByRole("button", { name: "恢复任务", exact: true }).click();
      await page.waitForFunction(() => document.querySelector(".task-status")?.dataset.state === "Succeeded");
      assert.equal(await readFile(path.join(work, "calls"), "utf8"), "one\ntwo\n");
      await running.stop();
      running = await server(path.join(root, "data"));
      await page.goto(running.url);
      await page.waitForFunction(() => document.querySelector('[data-module-id="module-2"] .stdout')?.textContent.includes("交付结果"));
      assert.equal(await page.getByRole("button", { name: "运行任务", exact: true }).count(), 0);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      assert.deepEqual(errors, []);
      if (process.env.ACCEPTANCE_DIR) {
        await mkdir(process.env.ACCEPTANCE_DIR, { recursive: true });
        await page.screenshot({ path: path.join(process.env.ACCEPTANCE_DIR, `task-${viewport.width}.png`), fullPage: true });
      }
    } finally {
      await browser?.close();
      await running?.stop();
      await rm(root, { recursive: true, force: true });
    }
  });
}
