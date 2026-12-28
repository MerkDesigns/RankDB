// Writes release/notes.md, the GitHub release's text: this version's What's New
// (src/text/whats-new.txt), titles in bold.
//
//   node scripts/write-release-notes.mjs <version>
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseWhatsNew } from "../src/data/whatsNewNotes.ts";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const version = process.argv[2];
if (!version) throw new Error("usage: node scripts/write-release-notes.mjs <version>");

const entry = parseWhatsNew(readFileSync(join(root, "src/text/whats-new.txt"), "utf8")).find((found) => found.version === version);
let titled = false;
const notes = (entry?.items ?? []).map(({ title, description }) => {
  if (title) titled = true;
  if (title) return [`- **${title}**`, description].filter(Boolean).join("\n");
  // Indented, a paragraph belongs to the title above it.
  return titled ? description.replace(/^/gm, "  ") : description;
});
if (notes.length === 0) throw new Error(`no What's New notes for ${version} in src/text/whats-new.txt`);

mkdirSync(join(root, "release"), { recursive: true });
writeFileSync(join(root, "release/notes.md"), `${notes.join("\n\n")}\n`);
console.log(`release/notes.md: ${notes.length} notes for ${version}`);
