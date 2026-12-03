"use strict";

// Pure helpers of the local-sources screen: turning the form into the command the
// backend validates, the other way round, the state texts and the output tail.
// Loaded as a classic script before sources-view.js and exported as CommonJS so
// Node can test it (source-form.test.js).

const LOG_CAP = 400;

// One argument per line; blank lines are ignored, other lines are kept exactly
// (no trimming inside: an argument may legitimately start or end with a space).
function parseArgs(text) {
  return String(text ?? "")
    .split(/\r?\n/)
    .filter((line) => line.trim() !== "");
}

function formToSource(v) {
  const timeout = Number.parseInt(v.timeout, 10);
  const cwd = String(v.cwd ?? "").trim();
  return {
    platform: v.platform,
    label: String(v.label ?? "").trim(),
    program: String(v.program ?? "").trim(),
    args: parseArgs(v.args),
    cwd: cwd === "" ? null : cwd,
    output: String(v.output ?? "").trim(),
    format: v.format,
    timeout_secs: Number.isFinite(timeout) && timeout > 0 ? timeout : null,
  };
}

function sourceToForm(src) {
  return {
    platform: src.platform,
    label: src.label ?? "",
    program: src.program ?? "",
    args: (src.args ?? []).join("\n"),
    cwd: src.cwd ?? "",
    output: src.output ?? "",
    format: src.format ?? "tiktok",
    timeout: src.timeout_secs == null ? "" : String(src.timeout_secs),
  };
}

// Short text for the state the backend reports.
function stateText(state) {
  switch (state?.state) {
    case "running":
      return "corriendo…";
    case "succeeded":
      return "terminó bien";
    case "failed":
      return state.code == null ? "falló" : `falló (código ${state.code})`;
    case "cancelled":
      return "cancelado";
    case "timed_out":
      return "pasó del tiempo máximo";
    case "error":
      return state.message || "error";
    default:
      return "";
  }
}

const isRunning = (state) => state?.state === "running";

// Appends a line keeping only the last `cap` lines. Returns the same array.
function pushLine(lines, line, cap = LOG_CAP) {
  lines.push(line);
  if (lines.length > cap) lines.splice(0, lines.length - cap);
  return lines;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { LOG_CAP, parseArgs, formToSource, sourceToForm, stateText, isRunning, pushLine };
}
