// The UI only needs task data, run requests, and module events.
// Calls made during a refresh share one subsequent snapshot. A mutation's
// caller must wait for a request started after that mutation, not an old list.
export function createRefreshQueue(refresh) {
  let active = null, queued = null;
  const start = () => {
    const next = Promise.resolve().then(refresh);
    active = next;
    const finish = () => { if (active === next) active = null; };
    next.then(finish, finish);
    return next;
  };
  return () => {
    if (queued) return queued;
    if (!active) return start();
    queued = active.catch(() => {}).then(() => {
      queued = null;
      return start();
    });
    return queued;
  };
}

// Completion events and user actions refresh immediately. Polling is only a
// fallback for progress and missed events, and never runs behind a hidden window.
// AM-CONTRACT PIR-01: 普通轮询不得推迟已排队的立即刷新。
export function createTaskPoller({ refresh, delay, onError, visibility = document, focus = null }) {
  let timer = null, immediatePending = false, stopped = false;
  const clear = () => { clearTimeout(timer); timer = null; immediatePending = false; };
  const paused = () => visibility.hidden || (focus && !visibility.hasFocus());
  const schedule = (milliseconds = delay()) => {
    if (milliseconds > 0 && immediatePending && !paused()) return;
    clear();
    if (stopped || paused()) return;
    immediatePending = milliseconds === 0;
    timer = setTimeout(async () => {
      timer = null;
      immediatePending = false;
      try { await refresh(); } catch (error) { onError(error); }
      finally { schedule(); }
    }, milliseconds);
  };
  const request = () => schedule(0);
  const changed = () => paused() ? clear() : request();
  visibility.addEventListener("visibilitychange", changed);
  focus?.addEventListener("focus", changed);focus?.addEventListener("blur", changed);
  return { schedule, request, stop() { stopped = true; clear(); visibility.removeEventListener("visibilitychange", changed);focus?.removeEventListener("focus", changed);focus?.removeEventListener("blur", changed); } };
}

export function createTransport() {
  const tauri = globalThis.__TAURI__;
  if (!tauri) return createBrowserTransport();
  return {
    nativeWindow: true,
    listTasks: () => tauri.core.invoke("list_tasks"),
    desktopReady: () => tauri.core.invoke("desktop_ready"),
    checkUpdate: () => tauri.core.invoke("check_update"),
    installUpdate: (tag) => tauri.core.invoke("install_update", { tag }),
    readClipboardImage: async () => new Uint8Array(await tauri.core.invoke("clipboard_image")),
    serviceOperation: (action, payload = {}) => tauri.core.invoke("service_operation", { action, payload }),
    taskOperation: (taskId, action, payload = {}) => tauri.core.invoke("task_operation", { taskId, action, payload }),
    createTask: (input) => tauri.core.invoke("create_task", { input }),
    taskAction: (taskId, action) => tauri.core.invoke("task_action", { taskId, action }),
    moduleLogs: (taskId, moduleId) => tauri.core.invoke("module_logs", { taskId, moduleId }),
    startModule: (taskId, moduleId) => tauri.core.invoke("start_module", { taskId, moduleId }),
    onModuleUpdate: (callback) => tauri.event.listen("module-update", ({ payload }) => callback(payload), { target: "main" }),
  };
}

function createBrowserTransport() {
  const request = async (url, body) => {
    const response = await fetch(url, {
      ...(body === undefined ? {} : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) }),
      redirect: "error",
    });
    if (!response.ok) throw new Error(await response.text() || `请求失败（HTTP ${response.status}）`);
    const text = await response.text();
    return text ? JSON.parse(text) : undefined;
  };
  return {
    logDownloadUrl: (taskId,moduleId,attempt,stream) => `/api/tasks/${encodeURIComponent(taskId)}/modules/${encodeURIComponent(moduleId)}/logs/${attempt}/${encodeURIComponent(stream)}`,
    serviceOperation: (action, payload = {}) => request(`/api/service/${encodeURIComponent(action)}`, payload),
    taskOperation: (taskId, action, payload = {}) => request(`/api/tasks/${encodeURIComponent(taskId)}/${action}`, payload),
    createTask: (input) => request("/api/tasks", input),
    taskAction: (taskId, action) => request(`/api/tasks/${encodeURIComponent(taskId)}/${action}`, {}),
    moduleLogs: (taskId, moduleId) => request(`/api/tasks/${encodeURIComponent(taskId)}/modules/${encodeURIComponent(moduleId)}/logs`),
    async listTasks() {
      const response = await fetch("/api/tasks", { redirect: "error" });
      if (!response.ok) throw new Error(`加载任务失败（HTTP ${response.status}）`);
      return response.json();
    },
    async startModule(taskId, moduleId) {
      const response = await fetch("/api/modules/start", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ taskId, moduleId }),
        redirect: "error",
      });
      if (!response.ok) throw new Error(await response.text() || `启动模块失败（HTTP ${response.status}）`);
    },
    onModuleUpdate(callback) {
      const source = new EventSource("/api/events");
      source.onmessage = ({ data }) => callback(JSON.parse(data));
      return () => source.close();
    },
  };
}
