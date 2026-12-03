"use strict";

// The front end is made of classic scripts (no modules, no build): every top-level
// function and const of one script is a global shared with all the others, and a
// later script silently replaces an earlier one that declares the same name. That
// once broke the unanswered list (a second `renderList`) and the cost gate (a
// second `openModal`). This test fails if two scripts declare the same top-level name.

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const APP = path.join(__dirname, "..");
// The scripts index.html loads, in order.
const html = fs.readFileSync(path.join(APP, "index.html"), "utf8");
const scripts = [...html.matchAll(/<script src="([^"]+)"><\/script>/g)].map((m) => m[1]);

function topLevelNames(source) {
  const names = [];
  for (const line of source.split("\n")) {
    // Only column 0: anything indented is inside a function or block.
    const m = /^(?:async\s+)?function\s+([A-Za-z_$][\w$]*)|^(?:const|let|var)\s+([A-Za-z_$][\w$]*)/.exec(line);
    if (m) names.push(m[1] ?? m[2]);
  }
  return names;
}

test("index.html loads the scripts this test knows about", () => {
  assert.ok(scripts.length >= 4, `found: ${scripts.join(", ")}`);
  for (const s of scripts) assert.ok(fs.existsSync(path.join(APP, s)), `${s} is missing`);
});

test("no two classic scripts declare the same top-level name", () => {
  const owner = new Map();
  const clashes = [];
  for (const file of scripts) {
    const source = fs.readFileSync(path.join(APP, file), "utf8");
    for (const name of topLevelNames(source)) {
      if (owner.has(name) && owner.get(name) !== file) {
        clashes.push(`${name}: ${owner.get(name)} and ${file}`);
      }
      owner.set(name, file);
    }
  }
  assert.deepEqual(clashes, [], `global name clashes:\n${clashes.join("\n")}`);
});

test("the check itself sees a clash", () => {
  assert.deepEqual(topLevelNames("function a() {}\nconst b = 1;\n  const inner = 2;\nasync function c() {}\n"), ["a", "b", "c"]);
});
