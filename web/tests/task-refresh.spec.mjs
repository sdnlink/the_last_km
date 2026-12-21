import test from "node:test";
import assert from "node:assert/strict";
import { createRefreshQueue } from "../transport.js";

function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

test("creation during a stale list waits for a fresh snapshot and coalesces polling", async () => {
  const entered = deferred(), release = deferred();
  let tasks = [], calls = 0, running = 0, maxRunning = 0;
  const refresh = createRefreshQueue(async () => {
    const snapshot = [...tasks];
    const call = ++calls;
    maxRunning = Math.max(maxRunning, ++running);
    if (call === 1) { entered.resolve(); await release.promise; }
    running--;
    return snapshot;
  });
  const polling = refresh();
  await entered.promise;
  tasks = ["new-task"];
  const afterCreation = refresh();
  assert.equal(refresh(), afterCreation);
  assert.equal(refresh(), afterCreation);
  release.resolve();
  assert.deepEqual(await polling, []);
  assert.deepEqual(await afterCreation, ["new-task"]);
  assert.equal(calls, 2);
  assert.equal(maxRunning, 1);
});

test("a failed stale refresh preserves the queued update and later retries", async () => {
  const entered = deferred(), release = deferred();
  let calls = 0;
  const refresh = createRefreshQueue(async () => {
    if (++calls === 1) { entered.resolve(); await release.promise; }
    if (calls === 3) throw new Error("new snapshot unavailable");
    return "updated-task";
  });
  const first = refresh();
  const failed = assert.rejects(first, /old snapshot unavailable/);
  await entered.promise;
  const queued = refresh();
  release.reject(new Error("old snapshot unavailable"));
  await failed;
  assert.equal(await queued, "updated-task");
  await assert.rejects(refresh(), /new snapshot unavailable/);
  assert.equal(await refresh(), "updated-task");
  assert.equal(calls, 4);
});

test('native focus polling pauses retries and removes listeners on shutdown',async()=>{
 const {createTaskPoller}=await import('../transport.js');
 const visibility=new EventTarget(),focus=new EventTarget();let focused=false,calls=0,errors=0;
 visibility.hidden=false;visibility.hasFocus=()=>focused;
 const poller=createTaskPoller({visibility,focus,delay:()=>5,refresh:async()=>{calls++;throw Error('读取失败');},onError:()=>errors++});
 poller.schedule();await new Promise(resolve=>setTimeout(resolve,15));assert.equal(calls,0);
 focused=true;focus.dispatchEvent(new Event('focus'));await new Promise(resolve=>setTimeout(resolve,15));assert.ok(calls>0);assert.equal(errors,calls);
 focused=false;focus.dispatchEvent(new Event('blur'));const before=calls;await new Promise(resolve=>setTimeout(resolve,15));assert.equal(calls,before);
 poller.stop();focused=true;focus.dispatchEvent(new Event('focus'));await new Promise(resolve=>setTimeout(resolve,15));assert.equal(calls,before);
});

test("a periodic schedule cannot postpone a pending immediate refresh", async t => {
  const {createTaskPoller} = await import("../transport.js");
  const visibility = new EventTarget();
  const refreshed = deferred();
  const poller = createTaskPoller({
    visibility, delay: () => 60000,
    refresh: async () => refreshed.resolve(),
    onError: t.assert.ifError,
  });
  t.after(() => poller.stop());
  visibility.dispatchEvent(new Event("visibilitychange"));
  poller.schedule();
  const refreshedPromptly = await Promise.race([
    refreshed.promise.then(() => true),
    new Promise(resolve => setTimeout(() => resolve(false), 100)),
  ]);
  assert.equal(refreshedPromptly, true);
});
