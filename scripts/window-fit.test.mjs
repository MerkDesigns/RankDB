import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { stripTypeScriptTypes } from "node:module";
import { test } from "node:test";
import { createContext, SourceTextModule, SyntheticModule } from "node:vm";

const source = stripTypeScriptTypes(await readFile(new URL("../src/platform/window.ts", import.meta.url), "utf8"));

/** Always the same "random" numbers for one seed. */
function randomFrom(seed) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The window code with a stand-in window whose every call takes `delay()` turns to arrive. */
async function fixture(delay) {
  const real = { width: 700, height: 900, min: 0, max: Infinity };
  const page = { frame: 700, calls: 0 };
  const later = async (action) => {
    page.calls++;
    for (let n = delay(); n > 0; n--) await null;
    const result = action();
    for (let n = delay(); n > 0; n--) await null;
    return result;
  };
  const resize = (width) => {
    real.width = Math.min(real.max, Math.max(real.min, width));
  };
  const appWindow = {
    scaleFactor: () => later(() => 1),
    innerSize: () => later(() => ({ width: real.width, height: real.height })),
    outerSize: () => later(() => ({ width: real.width + 16, height: real.height + 8 })),
    setMinSize: (size) => later(() => { real.min = Math.max(0, size.width - 16); if (real.min <= real.max) resize(real.width); }),
    setMaxSize: (size) => later(() => { real.max = size.width - 16; if (real.min <= real.max) resize(real.width); }),
    setSize: (size) => later(() => resize(size.width)),
  };
  const observers = [];
  const frame = { get offsetWidth() { return page.frame; } };
  const context = createContext({
    console,
    document: { querySelector: () => frame },
    ResizeObserver: class { constructor(callback) { observers.push(callback); } observe() {} },
    requestAnimationFrame: (callback) => setImmediate(callback),
    cancelAnimationFrame: (id) => clearImmediate(id),
  });
  const mocks = {
    "@tauri-apps/api/dpi": { LogicalSize: class { constructor(width, height) { Object.assign(this, { width, height }); } } },
    "@tauri-apps/api/window": { getCurrentWindow: () => appWindow },
    "../data/backend": { whenIdle: async () => {} },
    "../data/settingsStore": { flushSettings() {}, settingsStore: { get: () => ({ uiScale: 1 }), subscribe() {} } },
    "../lab/store": { labStore: { get: () => ({ chrome: "caption" }), subscribe() {} } },
  };
  const module = new SourceTextModule(source, { context });
  await module.link((name) => {
    const exports = mocks[name];
    assert.ok(exports, `Unexpected dependency: ${name}`);
    return new SyntheticModule(Object.keys(exports), function () {
      for (const [key, value] of Object.entries(exports)) this.setExport(key, value);
    }, { context });
  });
  await module.evaluate();
  module.namespace.startWindowFit();
  /** Until nothing has been asked of the window for a while. */
  const settle = async () => {
    for (let quiet = 0, last = -1; quiet < 20; quiet++) {
      if (page.calls !== last) quiet = 0;
      last = page.calls;
      await new Promise((resolve) => setImmediate(resolve));
    }
  };
  const layout = (width) => { page.frame = width; observers.forEach((callback) => callback()); };
  return { real, layout, settle, fit: module.namespace.fitWindowToContent };
}

test("the window ends at the layout's width, however two changes overlap", async () => {
  let wrong = 0;
  for (let seed = 1; seed <= 300; seed++) {
    const random = randomFrom(seed);
    const { real, layout, fit, settle } = await fixture(() => Math.floor(random() * 12));
    layout(650);
    void fit();
    for (let n = Math.floor(random() * 60); n > 0; n--) await null;
    layout(600);
    void fit();
    await settle();
    if (real.width !== 600 || real.min !== 600 || real.max !== 600) wrong++;
  }
  assert.equal(wrong, 0, `${wrong} of 300 overlaps left the window at the wrong width`);
});
