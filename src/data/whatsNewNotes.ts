/**
 * Reads src/text/whats-new.txt (docs/EDITING-TEXT.md): a line that is only a version number starts
 * that version's notes, a line starting with # is a bold title, a blank line starts a new
 * paragraph. Everything else is plain text, line breaks kept. Newest version first.
 * "[GitHub only]" at the start of a title is never shown; the Microsoft Store build leaves out that
 * title and everything under it.
 * scripts/write-release-notes.mjs reads the notes with it too, so it imports nothing.
 */
export interface WhatsNewItem {
  /** Null for a paragraph without one. */
  readonly title: string | null;
  readonly description: string;
}

export interface WhatsNewEntry {
  readonly version: string;
  readonly items: readonly WhatsNewItem[];
}

const VERSION_LINE = /^v?(\d+\.\d+\.\d+)$/i;
const TITLE_LINE = /^#+\s*(.+)$/;
const GITHUB_ONLY = /^\[GitHub only\]\s*/i;

export function parseWhatsNew(text: string, storeBuild = false): WhatsNewEntry[] {
  const entries: { version: string; items: { title: string | null; lines: string[] }[] }[] = [];
  let paragraph = false;
  let leftOut = false;
  for (const line of text.replace(/^\uFEFF/, "").split(/\r\n?|\n/).map((raw) => raw.trim())) {
    const version = line.match(VERSION_LINE)?.[1];
    const title = line.match(TITLE_LINE)?.[1];
    const items = entries.at(-1)?.items;
    if (version) {
      entries.push({ version, items: [] });
      paragraph = false;
      leftOut = false;
    } else if (!line) {
      paragraph = false;
    } else if (title) {
      leftOut = storeBuild && GITHUB_ONLY.test(title);
      if (!leftOut) items?.push({ title: title.replace(GITHUB_ONLY, ""), lines: [] });
      paragraph = true;
    } else if (leftOut) {
      continue;
    } else if (paragraph) {
      items?.at(-1)?.lines.push(line);
    } else {
      items?.push({ title: null, lines: [line] });
      paragraph = true;
    }
  }
  return entries
    .filter((entry) => entry.items.length > 0)
    .map(({ version, items }) => ({ version, items: items.map(({ title, lines }) => ({ title, description: lines.join("\n") })) }));
}
