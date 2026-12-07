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
  let saved=normalizeLayout(layout);try{saved=saveLayout(layout, storage);}catch{/* Layout remains usable when storage is unavailable. */}
  applyLayout(root, saved);
  return saved;
}

export function initializeLayout({ root, button, storage = globalThis.localStorage }) {
  let layout = applyLayoutPreset(root, loadLayout(storage), storage);
  const divider=root.querySelector?.('#workspace-divider');
  const updateButton = () => {
    button.setAttribute("aria-label", layout.mode === "custom" ? "恢复自动布局" : "使用自定义布局");
    button.setAttribute("aria-pressed", String(layout.mode === "custom"));
    divider?.setAttribute('aria-valuenow',String(Math.round(layout.sidebarPercent)));
  };
  updateButton();
  button.addEventListener("click", () => {
    layout = layout.mode === "custom"
      ? normalizeLayout({ mode: "narrow", sidebarPercent: 23 })
      : switch_to_custom_layout(layout);
    layout = applyLayoutPreset(root, layout, storage);
    updateButton();
  });
  if(divider){
    let drag=null;
    const change=percent=>{layout=applyLayout(root,switch_to_custom_layout(layout,percent));updateButton();};
    const finish=cancel=>{if(!drag)return;if(cancel)layout=applyLayout(root,drag.layout);else layout=applyLayoutPreset(root,layout,storage);drag=null;delete root.dataset.resizing;updateButton();};
    divider.addEventListener('pointerdown',event=>{if(event.button!==0)return;event.preventDefault();drag={layout:{...layout},pointer:event.pointerId};divider.setPointerCapture(event.pointerId);root.dataset.resizing='true';divider.focus();});
    divider.addEventListener('pointermove',event=>{if(!drag||drag.pointer!==event.pointerId)return;const bounds=root.getBoundingClientRect();change((event.clientX-bounds.left)/bounds.width*100);});
    divider.addEventListener('pointerup',()=>finish(false));divider.addEventListener('pointercancel',()=>finish(true));divider.addEventListener('lostpointercapture',()=>finish(false));
    divider.addEventListener('keydown',event=>{if(event.isComposing)return;if(event.key==='Escape'&&drag){finish(true);return;}if(!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;event.preventDefault();const actual=root.querySelector('aside').getBoundingClientRect().width/root.getBoundingClientRect().width*100;change(event.key==='Home'?18:event.key==='End'?45:actual+(event.key==='ArrowRight'?1:-1));layout=applyLayoutPreset(root,layout,storage);});
  }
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
