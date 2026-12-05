export function initializeSettings(transport, report) {
  const open = document.querySelector("#agent-settings");
  const dialog = document.querySelector("#settings-dialog");
  const form = document.querySelector("#settings-form");
  const list = document.querySelector("#provider-list");
  const output = document.querySelector("#provider-result");
  let loading = false;
  const value = (name) => form.elements.namedItem(name).value;
  async function refresh() {
    const config = await transport.serviceOperation("config");
    list.replaceChildren();
    for (const [id, provider] of Object.entries(config.providers)) {
      const row = document.createElement("tr");
      for (const text of [id, provider.available ? "已发现" : "未安装", config.settings.agents[id]?.api_key_set ? "已保存凭据" : ""]) {
        const cell = document.createElement("td"); cell.textContent = text; row.append(cell);
      }
      row.tabIndex = 0;
      const choose = () => { form.elements.namedItem("provider").value = id; form.elements.namedItem("executable").value = provider.executable || ""; };
      row.addEventListener("click", choose); row.addEventListener("keydown", (event) => { if (event.key === "Enter") choose(); });
      list.append(row);
    }
  }
  open.addEventListener("click", async () => {
    dialog.showModal(); output.textContent = "";
    try { await refresh(); } catch (error) { report(error); }
  });
  document.querySelector("#close-settings").addEventListener("click", () => dialog.close());
  async function action(name, payload) {
    if (loading) return;
    loading = true;
    for (const button of form.querySelectorAll("button")) button.disabled = true;
    try {
      const result = await transport.serviceOperation(name, payload);
      output.textContent = result.stdout || result.stderr || "配置已保存";
      if (result.success === false) output.textContent = `执行失败：${output.textContent}`;
      form.elements.namedItem("api-key").value = "";
      await refresh();
    } catch (error) { output.textContent = String(error); }
    finally { loading = false; for (const button of form.querySelectorAll("button")) button.disabled = false; }
  }
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const profile = { id: value("provider"), enabled: true, auth_mode: value("auth-mode"), model: value("model"), endpoint: value("endpoint"), executable: value("executable"), api_key: value("api-key") };
    void action("agents-save", { complete: true, agents: [profile] });
  });
  document.querySelector("#probe-provider").addEventListener("click", () => { void action("agents-probe", { provider: value("provider") }); });
  document.querySelector("#install-provider").addEventListener("click", () => { void action("agents-install", { provider: value("provider") }); });
}
