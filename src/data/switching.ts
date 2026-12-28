import { invoke } from "@tauri-apps/api/core";
import type { AppSettings } from "./settingsStore";

/** Whether this RankDB can switch Battle.net's account (installed, and not the Store build). */
let available = false;

/** Asked once, before the settings load and the first render. */
export async function initSwitching(): Promise<void> {
  available = await invoke<boolean>("switching_available").catch(() => false);
}

export const switchingAvailable = () => available;
export const showsSwitchButton = (settings: Pick<AppSettings, "showSwitchButton">) => available && settings.showSwitchButton;
