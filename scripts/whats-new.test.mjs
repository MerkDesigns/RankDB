import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { parseWhatsNew } from "../src/data/whatsNewNotes.ts";

test("only lines starting with # are titles", () => {
  const text = "1.0.1\r\n\r\n# First\r\nOne.\r\nTwo.\r\n\r\nA paragraph: with (signs)\r\n- and a list\r\n\r\n#No space\r\n\r\n\r\nv1.0.0\r\nPlain #1";
  assert.deepEqual(parseWhatsNew(text), [
    { version: "1.0.1", items: [
      { title: "First", description: "One.\nTwo." },
      { title: null, description: "A paragraph: with (signs)\n- and a list" },
      { title: "No space", description: "" },
    ] },
    { version: "1.0.0", items: [{ title: null, description: "Plain #1" }] },
  ]);
});

test("a title needs no blank line before it, and a version without notes is left out", () => {
  assert.deepEqual(parseWhatsNew("before any version\n2.0.0\n\n1.0.0\nText\n# Title\nMore\n#\n"), [
    { version: "1.0.0", items: [{ title: null, description: "Text" }, { title: "Title", description: "More\n#" }] },
  ]);
});

test("the Store build leaves out what only the GitHub version has", () => {
  const text = "1.0.1\n# [GitHub only] Switching\nOne.\n\nMore about it.\n# Copying\nTwo.\n1.0.0\n# [GitHub only] Alone\nText";
  assert.deepEqual(parseWhatsNew(text, true), [{ version: "1.0.1", items: [{ title: "Copying", description: "Two." }] }]);
  const [latest] = parseWhatsNew(text);
  assert.deepEqual(latest.items.map((item) => item.title), ["Switching", null, "Copying"]);
});

test("the shipped notes don't mention account switching in the Store build", () => {
  const notes = readFileSync(new URL("../src/text/whats-new.txt", import.meta.url), "utf8");
  assert.doesNotMatch(JSON.stringify(parseWhatsNew(notes, true)), /switch|GitHub only/i);
  assert.doesNotMatch(JSON.stringify(parseWhatsNew(notes)), /GitHub only/i);
});
