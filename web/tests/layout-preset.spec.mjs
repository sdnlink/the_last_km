import test from "node:test";
import assert from "node:assert/strict";
import { applyLayoutPreset, initializeLayout } from "../layout.js";

function memoryStorage(initial = null) {
  const values = new Map(initial === null ? [] : [["auto-monitor-layout-v1", initial]]);
  return {
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    readLayout: () => JSON.parse(values.get("auto-monitor-layout-v1")),
  };
}

function fakeRoot() {
  const declarations = new Map();
  return {
    dataset: {},
    style: { setProperty: (key, value) => declarations.set(key, value) },
    declarations,
  };
}

function fakeButton() {
  const listeners = new Map();
  const attributes = new Map();
  return {
    textContent: "",
    addEventListener: (name, callback) => listeners.set(name, callback),
    setAttribute: (name, value) => attributes.set(name, value),
    getAttribute: (name) => attributes.get(name),
    click: () => listeners.get("click")(),
  };
}

function startPageLayout(storage) {
  const root = fakeRoot();
  const button = fakeButton();
  const getLayout = initializeLayout({ root, button, storage });
  return { root, button, getLayout };
}

test("page layout initialization, toggle, persistence, and reload use the shared entry point", () => {
  const storage = memoryStorage();
  const firstPage = startPageLayout(storage);
  const narrow = { mode: "narrow", sidebarPercent: 23 };
  assert.deepEqual(firstPage.getLayout(), narrow);
  assert.equal(firstPage.root.dataset.layoutMode, "narrow");
  assert.equal(firstPage.root.declarations.get("--sidebar-percent"), "23%");
  assert.equal(firstPage.button.getAttribute("aria-label"), "使用自定义布局");
  assert.equal(firstPage.button.getAttribute("aria-pressed"), "false");

  firstPage.button.click();
  const custom = { mode: "custom", sidebarPercent: 30 };
  assert.deepEqual(firstPage.getLayout(), custom);
  assert.deepEqual(storage.readLayout(), custom);
  assert.equal(firstPage.root.dataset.layoutMode, "custom");
  assert.equal(firstPage.root.declarations.get("--sidebar-percent"), "30%");
  assert.equal(firstPage.button.getAttribute("aria-label"), "恢复自动布局");
  assert.equal(firstPage.button.getAttribute("aria-pressed"), "true");

  const reloadedPage = startPageLayout(storage);
  assert.deepEqual(reloadedPage.getLayout(), custom);
  assert.deepEqual(storage.readLayout(), custom);
  assert.equal(reloadedPage.root.dataset.layoutMode, "custom");
  assert.equal(reloadedPage.root.declarations.get("--sidebar-percent"), "30%");
  assert.equal(reloadedPage.button.getAttribute("aria-label"), "恢复自动布局");
});

test("malformed saved page layout initializes with the narrow preset", () => {
  const page = startPageLayout(memoryStorage("not-json"));
  assert.deepEqual(page.getLayout(), { mode: "narrow", sidebarPercent: 23 });
  assert.equal(page.root.dataset.layoutMode, "narrow");
  assert.equal(page.root.declarations.get("--sidebar-percent"), "23%");
});


test("applyLayoutPreset persists and applies the selected preset", () => {
  const storage = memoryStorage();
  const root = fakeRoot();
  const result = applyLayoutPreset(root, { mode: "custom", sidebarPercent: 38 }, storage);

  assert.deepEqual(result, { mode: "custom", sidebarPercent: 38 });
  assert.deepEqual(storage.readLayout(), result);
  assert.equal(root.dataset.layoutMode, "custom");
  assert.equal(root.declarations.get("--sidebar-percent"), "38%");
});
