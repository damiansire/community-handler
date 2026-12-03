"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const f = require("./source-form.js");

test("args: one per line, blank lines ignored, spaces inside kept", () => {
  assert.deepEqual(f.parseArgs("--fetch\n\n  --name  \r\nlast"), ["--fetch", "  --name  ", "last"]);
  assert.deepEqual(f.parseArgs(""), []);
  assert.deepEqual(f.parseArgs(null), []);
});

test("form becomes the command the backend validates", () => {
  const src = f.formToSource({
    platform: "tiktok",
    label: "  Get comments ",
    program: " node ",
    args: "a.js\n--out",
    cwd: "   ",
    output: " out.json ",
    format: "tiktok",
    timeout: "90",
  });
  assert.deepEqual(src, {
    platform: "tiktok",
    label: "Get comments",
    program: "node",
    args: ["a.js", "--out"],
    cwd: null,
    output: "out.json",
    format: "tiktok",
    timeout_secs: 90,
  });
});

test("an empty or invalid timeout means the default (null)", () => {
  for (const t of ["", "abc", "0", "-5", undefined]) {
    assert.equal(f.formToSource({ platform: "youtube", format: "common", timeout: t }).timeout_secs, null, String(t));
  }
});

test("the form round-trips through a source", () => {
  const form = {
    platform: "youtube",
    label: "L",
    program: "tool",
    args: "x\ny",
    cwd: "work",
    output: "o.json",
    format: "common",
    timeout: "60",
  };
  assert.deepEqual(f.sourceToForm(f.formToSource(form)), form);
  const empty = f.sourceToForm({ platform: "tiktok", program: "p", output: "o", format: "tiktok" });
  assert.equal(empty.args, "");
  assert.equal(empty.cwd, "");
  assert.equal(empty.timeout, "");
});

test("state texts", () => {
  assert.equal(f.stateText({ state: "running" }), "corriendo…");
  assert.equal(f.stateText({ state: "succeeded" }), "terminó bien");
  assert.equal(f.stateText({ state: "failed", code: 3 }), "falló (código 3)");
  assert.equal(f.stateText({ state: "failed", code: null }), "falló");
  assert.equal(f.stateText({ state: "cancelled" }), "cancelado");
  assert.equal(f.stateText({ state: "timed_out" }), "pasó del tiempo máximo");
  assert.equal(f.stateText({ state: "error", message: "boom" }), "boom");
  assert.equal(f.stateText({ state: "idle" }), "");
  assert.equal(f.isRunning({ state: "running" }), true);
  assert.equal(f.isRunning({ state: "idle" }), false);
});

test("the output tail keeps only the last lines", () => {
  const lines = [];
  for (let i = 0; i < 10; i++) f.pushLine(lines, i, 4);
  assert.deepEqual(lines, [6, 7, 8, 9]);
});
