import { uiText } from "../text/index";
import { invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";
import { dialogs } from "../ui/appActions";
import { showError, showToast } from "../ui/toasts";
import type { Account } from "./accounts";
import { command } from "./backend";
import { ensureCredentialsUnlocked, subscribeCredentialSecurity } from "./credentialSecurity";
import { isSavedData } from "./rosterStore";
import { settingsStore } from "./settingsStore";
import { switchingAvailable } from "./switching";

/**
 * Switching the account Battle.net is signed in to (Rust: src-tauri/src/battlenet/). The page only
 * names accounts by ID; emails and passwords stay in Rust.
 *
 * Nothing waits for Battle.net: another switch can be clicked at any time, and the latest one wins.
 */

/** `attention`: Battle.net's login page is open and needs the user. */
export type SwitchState = "ready" | "working" | "current" | "attention";
type SignIn = "done" | "cancelled" | "needsLogin" | "needsPassword" | "refused" | "needsTerms" | "needsUser";

interface State {
  /** The accounts with the email Battle.net signs in to: one, unless two share an email. */
  readonly current: readonly number[];
  readonly working: number | null;
  readonly attention: number | null;
}

let state: State = { current: [], working: null, attention: null };
let latest = 0;
/** The latest click, so clicking the same button again and again starts nothing new. */
let lastClick: { readonly accountId: number; readonly at: number; pending: boolean } | null = null;
/** Clicks on the same account this soon after each other count as one. */
const REPEAT_MS = 2000;
/** Longer than a sign-in takes: after this a click counts again, in case one hangs. */
const PENDING_MS = 15_000;
let refreshes = 0;
const listeners = new Set<() => void>();

function set(patch: Partial<State>) {
  state = { ...state, ...patch };
  listeners.forEach((listener) => listener());
}

function switchState(accountId: number): SwitchState {
  if (state.working === accountId) return "working";
  if (state.attention === accountId) return "attention";
  return state.current.includes(accountId) ? "current" : "ready";
}

export function useSwitchState(accountId: number): SwitchState {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => switchState(accountId),
  );
}

/** Which account is signed in. Unknown while credentials are locked: then the last answer stays. */
export async function refreshCurrentAccount(): Promise<void> {
  if (!switchingAvailable() || !isSavedData()) return;
  const refresh = ++refreshes;
  try {
    const current = await command<number[] | null>("battlenet_accounts");
    if (current && refresh === refreshes) set({ current });
  } catch (error) {
    // Only the check mark depends on it; a switch reports the same problem.
    console.error("Could not read Battle.net's account", error);
  }
}

/** Battle.net's account can also change outside RankDB, so it's read again on coming back. */
export function startAccountSwitching() {
  if (!switchingAvailable()) return;
  void refreshCurrentAccount();
  window.addEventListener("focus", () => void refreshCurrentAccount());
  subscribeCredentialSecurity(() => void refreshCurrentAccount());
}

/** Whether this account was only just clicked, or is still signing in from that click. */
function isRepeatedClick(accountId: number): boolean {
  if (lastClick?.accountId !== accountId) return false;
  const age = performance.now() - lastClick.at;
  return age < (lastClick.pending ? PENDING_MS : REPEAT_MS);
}

/** A switch button. It never asks first, also while Overwatch runs (by request). */
export async function switchAccount(account: Account): Promise<void> {
  if (!isSavedData()) {
    showToast({ title: uiText("clipboard.dummy.title"), message: uiText("clipboard.dummy.description") });
    return;
  }
  if (!account.hasEmail) {
    dialogs.open({ kind: "credentials", accountId: account.id });
    return;
  }
  if (!(await ensureCredentialsUnlocked())) return;
  if (isRepeatedClick(account.id)) return;
  const thisClick = { accountId: account.id, at: performance.now(), pending: true };
  lastClick = thisClick;
  const isCurrent = state.current.includes(account.id);
  const click = ++latest;
  const superseded = () => click !== latest;
  // Clicking the signed-in account only brings Battle.net up: nothing to wait for.
  set({ working: isCurrent ? null : account.id, attention: null });
  try {
    const turn = await command<number>("prepare_switch", { accountId: account.id });
    if (!(await invoke<boolean>("run_switch", { turn })) || superseded()) return;
    refreshes++;
    if (!isCurrent) set({ current: [account.id] });
    const result = await invoke<SignIn>("finish_switch", { turn, fillIn: settingsStore.get().signInAutomatically });
    thisClick.pending = false;
    if (superseded()) return;
    if (result === "done" || result === "cancelled") {
      set({ working: null });
    } else {
      set({ working: null, attention: account.id });
      reportSignIn(result);
      if ((await invoke<boolean>("wait_for_login", { turn })) && !superseded()) set({ attention: null });
    }
  } catch (error) {
    thisClick.pending = false;
    if (superseded()) return;
    set({ working: null, attention: null });
    showError(uiText("switching.failed"), error);
  }
  void refreshCurrentAccount();
}

function reportSignIn(result: Exclude<SignIn, "done" | "cancelled">) {
  const message = {
    needsLogin: uiText("switching.needsLogin"),
    needsPassword: uiText("switching.needsPassword"),
    refused: uiText("switching.refused"),
    needsTerms: uiText("switching.needsTerms"),
    needsUser: uiText("switching.needsUser"),
  }[result];
  showToast({ tone: "warning", title: uiText("switching.attention"), message });
}
