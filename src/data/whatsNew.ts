import { STORE_BUILD } from "../platform/channel";
import notes from "../text/whats-new.txt?raw";
import { parseWhatsNew, type WhatsNewEntry } from "./whatsNewNotes";

/** What's New, shown once after an update (and from Settings → Misc). Written in src/text/whats-new.txt. */
export const WHATS_NEW: readonly WhatsNewEntry[] = parseWhatsNew(notes, STORE_BUILD);
