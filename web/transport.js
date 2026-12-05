// The UI only needs task data, run requests, and module events.
export function createTransport() {
  const tauri = globalThis.__TAURI__;
  if (!tauri) return createBrowserTransport();
  return {
    listTasks: () => tauri.core.invoke("list_tasks"),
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
