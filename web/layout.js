// AM-CONTRACT DIALOG_DISMISS: 输入沿冻结签名，约束：WeakSet幂等初始化document；共享outside(event)仅接受事件target为dialog:modal且坐标在边框外；pointerdown先清空手势，仅primary/button0外部登记dialog/pointerId；pointerup同指针同modal外部登记released，否则清理；click先复制共享手势到局部snapshot，再清空共享手势，仅用snapshot核对released、target、pointerId、坐标，close(cancel)、preventDefault并stopImmediatePropagation；所有其他情况不关闭；pointercancel/blur/捕获close/toggle重置；返回或重复初始化不新增监听；动态modal事件委托。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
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

const dismissDocuments = new WeakSet();
export function initializeDialogDismiss(root = document) {
  if (dismissDocuments.has(root)) return;
  dismissDocuments.add(root);
  let gesture = null;
  const reset = () => { gesture = null; };
  const outside = event => {
    const dialog = event.target;
    if (!dialog?.matches?.('dialog:modal')) return null;
    const bounds = dialog.getBoundingClientRect();
    return event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom ? dialog : null;
  };
  root.addEventListener('pointerdown', event => {
    reset();
    const dialog = outside(event);
    if (dialog && event.isPrimary && event.button === 0) gesture = {dialog, pointerId:event.pointerId, released:false};
  }, true);
  root.addEventListener('pointerup', event => {
    if (gesture && gesture.pointerId === event.pointerId && gesture.dialog === outside(event) && event.isPrimary && event.button === 0) gesture.released = true;
    else reset();
  }, true);
  root.addEventListener('click', event => {
    const snapshot = gesture; reset();
    if (!snapshot?.released || snapshot.pointerId !== event.pointerId || snapshot.dialog !== outside(event) || event.button !== 0) return;
    event.preventDefault(); event.stopImmediatePropagation();
    snapshot.dialog.close('cancel');
  }, true);
  for (const name of ['pointercancel','close','toggle']) root.addEventListener(name, reset, true);
  root.defaultView.addEventListener('blur', reset);
}
