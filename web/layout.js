const STORAGE_KEY = "auto-monitor-layout-v1";
const DEFAULT_LAYOUT = Object.freeze({ mode: "narrow", sidebarPercent: 23 });

export function normalizeLayout(value) {
  if (!value || typeof value !== "object") return { ...DEFAULT_LAYOUT };
  const percent = Number(value.sidebarPercent);
  return {
    mode: value.mode === "custom" ? "custom" : "narrow",
    sidebarPercent: Number.isFinite(percent) ? Math.min(45, Math.max(18, percent)) : DEFAULT_LAYOUT.sidebarPercent,
  };
}

export function switch_to_custom_layout(layout, sidebarPercent = 30) {
  return normalizeLayout({ ...layout, mode: "custom", sidebarPercent });
}

export function loadLayout(storage = globalThis.localStorage) {
  try {
    const saved = storage?.getItem(STORAGE_KEY);
    return saved ? normalizeLayout(JSON.parse(saved)) : { ...DEFAULT_LAYOUT };
  } catch {
    return { ...DEFAULT_LAYOUT };
  }
}

export function saveLayout(layout, storage = globalThis.localStorage) {
  const normalized = normalizeLayout(layout);
  storage?.setItem(STORAGE_KEY, JSON.stringify(normalized));
  return normalized;
}

export function applyLayout(root, layout) {
  const normalized = normalizeLayout(layout);
  root.dataset.layoutMode = normalized.mode;
  root.style.setProperty("--sidebar-percent", `${normalized.sidebarPercent}%`);
  return normalized;
}

export function applyLayoutPreset(root, layout, storage = globalThis.localStorage) {
  const saved = saveLayout(layout, storage);
  applyLayout(root, saved);
  return saved;
}

export function initializeLayout({ root, button, storage = globalThis.localStorage }) {
  let layout = applyLayoutPreset(root, loadLayout(storage), storage);
  const updateButton = () => {
    button.setAttribute("aria-label", layout.mode === "custom" ? "恢复自动布局" : "使用自定义布局");
    button.setAttribute("aria-pressed", String(layout.mode === "custom"));
  };
  updateButton();
  button.addEventListener("click", () => {
    layout = layout.mode === "custom"
      ? normalizeLayout({ mode: "narrow", sidebarPercent: 23 })
      : switch_to_custom_layout(layout);
    layout = applyLayoutPreset(root, layout, storage);
    updateButton();
  });
  return () => ({ ...layout });
}

export function initializeTheme(root, button, storage = globalThis.localStorage) {
  let theme = "light";
  try { if (storage?.getItem("auto-monitor-theme") === "dark") theme = "dark"; } catch { /* Keep the usable default when storage is unavailable. */ }
  const apply = () => {
    root.dataset.theme = theme;
    button.setAttribute("aria-pressed", String(theme === "dark"));
    button.setAttribute("aria-label", theme === "dark" ? "切换浅色主题" : "切换深色主题");
  };
  apply();
  button.addEventListener("click", () => {
    theme = theme === "dark" ? "light" : "dark";
    apply();
    try { storage?.setItem("auto-monitor-theme", theme); } catch { /* Theme switching still works for this window. */ }
  });
}
