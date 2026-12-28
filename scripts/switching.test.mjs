import { uiText } from "../src/text/index.ts";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { stripTypeScriptTypes } from "node:module";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { createContext, SourceTextModule, SyntheticModule } from "node:vm";

const source = stripTypeScriptTypes(await readFile(new URL("../src/data/battlenet.ts", import.meta.url), "utf8"));
const one = { id: 1, hasEmail: true };
const two = { id: 2, hasEmail: true };

/** The clicks with a stand-in for Rust. Each sign-in stays open until `model.finish(result)`. */
async function fixture({ current = [], unlock = async () => true } = {}) {
  const model = { now: 10_000, prepared: [], fillIn: [], toasts: [], dialogs: [], finish: null };
  const context = createContext({ performance: { now: () => model.now }, console, window: { addEventListener() {} } });
  const mocks = {
    "../text/index": { uiText },
    "@tauri-apps/api/core": {
      invoke: async (name, args) => {
        if (name === "run_switch") return true;
        if (name === "wait_for_login") return new Promise(() => {});
        assert.equal(name, "finish_switch");
        model.fillIn.push(args.fillIn);
        return new Promise((resolve) => { model.finish = resolve; });
      },
    },
    react: { useSyncExternalStore: (_subscribe, snapshot) => snapshot() },
    "../ui/appActions": { dialogs: { open: (value) => model.dialogs.push(value.kind) } },
    "../ui/toasts": { showError: (title) => model.toasts.push(title), showToast: ({ message }) => model.toasts.push(message) },
    "./backend": {
      command: async (name, args) => {
        if (name === "battlenet_accounts") return model.prepared.length ? [model.prepared.at(-1)] : current;
        assert.equal(name, "prepare_switch");
        return model.prepared.push(args.accountId);
      },
    },
    "./credentialSecurity": { ensureCredentialsUnlocked: unlock, subscribeCredentialSecurity() {} },
    "./rosterStore": { isSavedData: () => true },
    "./settingsStore": { settingsStore: { get: () => ({ signInAutomatically: true }) } },
    "./switching": { switchingAvailable: () => true },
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
  const { switchAccount, refreshCurrentAccount, useSwitchState } = module.namespace;
  await refreshCurrentAccount();
  const click = async (account) => { void switchAccount(account); await setImmediate(); };
  const finish = async (result) => { model.finish(result); await setImmediate(); };
  return { model, click, finish, state: useSwitchState };
}

test("clicking an account again while it signs in does nothing", async () => {
  const { model, click, finish, state } = await fixture();
  for (let n = 0; n < 6; n++) {
    await click(one);
    model.now += 1500;
    assert.equal(state(1), "working");
  }
  assert.deepEqual(model.prepared, [1]);
  assert.deepEqual(model.fillIn, [true]);
  await finish("done");
  assert.equal(state(1), "current");
});

test("quick repeats on the signed-in account count as one", async () => {
  const { model, click, finish } = await fixture({ current: [1] });
  await click(one);
  await finish("done");
  for (let n = 0; n < 5; n++) await click(one);
  assert.deepEqual(model.prepared, [1]);
  model.now += 2000;
  await click(one);
  assert.deepEqual(model.prepared, [1, 1]);
});

test("another account takes over at once, also back and forth", async () => {
  const { model, click, state } = await fixture();
  await click(one);
  await click(two);
  assert.equal(state(1), "ready");
  assert.equal(state(2), "working");
  await click(one);
  assert.deepEqual(model.prepared, [1, 2, 1]);
});

test("a sign-in that hangs or needs the user can be started again", async () => {
  const { model, click, finish, state } = await fixture();
  await click(one);
  model.now += 15_000;
  await click(one);
  assert.deepEqual(model.prepared, [1, 1]);
  await finish("needsUser");
  assert.equal(state(1), "attention");
  assert.equal(model.toasts.length, 1);
  model.now += 2000;
  await click(one);
  assert.deepEqual(model.prepared, [1, 1, 1]);
});

test("clicks while credentials are locked switch once after the unlock, or not at all", async () => {
  for (const unlocked of [true, false]) {
    let answer;
    const prompt = new Promise((resolve) => { answer = resolve; });
    const { model, click } = await fixture({ unlock: () => prompt });
    await click(one);
    await click(one);
    assert.deepEqual(model.prepared, []);
    answer(unlocked);
    await setImmediate();
    assert.deepEqual(model.prepared, unlocked ? [1] : []);
  }
});

test("an account without an email opens its credentials instead", async () => {
  const { model, click } = await fixture();
  await click({ id: 3, hasEmail: false });
  assert.deepEqual(model.dialogs, ["credentials"]);
  assert.deepEqual(model.prepared, []);
});

const settingsSource = stripTypeScriptTypes(await readFile(new URL("../src/data/settingsStore.ts", import.meta.url), "utf8"));

/** Starts the settings on what the database holds, and returns them with what was written back. */
async function startSettings(database, canSwitch) {
  const context = createContext({ console, setTimeout, clearTimeout, window: { addEventListener() {} } });
  const mocks = {
    react: { useSyncExternalStore: (_subscribe, snapshot) => snapshot() },
    "./switching": { switchingAvailable: () => canSwitch },
    "./backend": {
      command: async (name, args) => {
        if (name === "load_settings") return { ...database };
        assert.equal(name, "save_settings");
        Object.assign(database, args.values);
      },
    },
  };
  const module = new SourceTextModule(settingsSource, { context });
  await module.link((name) => {
    const exports = mocks[name];
    assert.ok(exports, `Unexpected dependency: ${name}`);
    return new SyntheticModule(Object.keys(exports), function () {
      for (const [key, value] of Object.entries(exports)) this.setExport(key, value);
    }, { context });
  });
  await module.evaluate();
  await module.namespace.initSettings();
  await module.namespace.flushSettings();
  return module.namespace.settingsStore.get();
}

test("a new installation has the switch button, automatic sign-in and no credential buttons", async () => {
  const database = {};
  const first = await startSettings(database, true);
  assert.equal(first.showSwitchButton, true);
  assert.equal(first.signInAutomatically, true);
  assert.equal(first.showCredentialButtons, false);
  // The second start, now with a version on record, must not take it for an older installation.
  database.lastSeenVersion = "1.0.4";
  assert.equal((await startSettings(database, true)).showCredentialButtons, false);
});

test("without Battle.net a new installation keeps the credential buttons", async () => {
  assert.equal((await startSettings({}, false)).showCredentialButtons, true);
});

test("an update keeps the credential buttons, unless they were turned off", async () => {
  const updated = await startSettings({ lastSeenVersion: "1.0.3" }, true);
  assert.equal(updated.showCredentialButtons, true);
  assert.equal(updated.signInAutomatically, true);
  assert.equal((await startSettings({ lastSeenVersion: "1.0.4", showCredentialButtons: false }, true)).showCredentialButtons, false);
});
