import assert from "node:assert/strict";
import { test } from "node:test";
import { countSecretClick } from "../src/data/secretDesigns.ts";

const clicks = (...times) => times.map((time) => countSecretClick(time));

test("five clicks within a second unlock the secret designs, once", () => {
  assert.deepEqual(clicks(1000, 1250, 1500, 1750, 2000), [false, false, false, false, true]);
  // The next click starts over.
  assert.deepEqual(clicks(2050, 2100, 2150, 2200), [false, false, false, false]);
});

test("slower clicks don't, but the last five count whatever came before", () => {
  assert.deepEqual(clicks(10_000, 10_300, 10_600, 10_900, 11_200), [false, false, false, false, false]);
  assert.deepEqual(clicks(11_350, 11_400), [false, true]);
});
