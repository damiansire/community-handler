"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const f = require("./pending-filter.js");

// Invented items in the shape the Rust core returns.
function item(id, over = {}) {
  return {
    platform: "tiktok",
    post_id: "p1",
    thread_id: id,
    kind: "new",
    content: "opinion",
    root_text: null,
    my_last_reply: null,
    thread_len: 1,
    message: {
      id,
      user: "ana_demo",
      display_name: "Ana",
      text: "texto",
      published_at: "2026-11-30T10:00:00Z",
      likes: 0,
      is_mine: false,
      reply_to: null,
    },
    ...over,
  };
}
const withMsg = (id, msg, over = {}) => {
  const base = item(id, over);
  // The display name follows the handle unless the test sets it.
  return { ...base, message: { ...base.message, display_name: msg.user ?? base.message.display_name, ...msg } };
};

const sample = () => [
  withMsg("a", { text: "Cuándo sale la parte 5?", user: "ana_demo", likes: 5 }, { content: "asks_more" }),
  withMsg("b", { text: "jajaja genial", user: "beto_demo", published_at: "2026-11-30T12:00:00Z", likes: 9 }, { content: "praise", platform: "youtube", post_id: "v1" }),
  withMsg("c", { text: "primero", user: "ana_demo", published_at: "2026-11-30T08:00:00Z" }, { content: "first_second", kind: "follow_up", root_text: "hola ÁNA" }),
  withMsg("d", { text: "la 2", user: "caro_demo", published_at: "2026-11-30T11:00:00Z", likes: 1 }, { content: "short", post_id: "p2" }),
];

test("fold removes accents and case", () => {
  assert.equal(f.fold("Cuándo ÁNA"), "cuando ana");
  assert.equal(f.fold(null), "");
});

test("no filters returns everything, newest first", () => {
  const out = f.applyFilters(sample(), f.emptyFilters());
  assert.deepEqual(out.map((i) => i.message.id), ["b", "d", "a", "c"]);
});

test("sort by oldest and by likes", () => {
  const items = sample();
  assert.deepEqual(f.sortItems(items, "old").map((i) => i.message.id), ["c", "a", "d", "b"]);
  assert.deepEqual(f.sortItems(items, "likes").map((i) => i.message.id), ["b", "a", "d", "c"]);
});

test("filters by platform", () => {
  const out = f.applyFilters(sample(), { ...f.emptyFilters(), platform: "youtube" });
  assert.deepEqual(out.map((i) => i.message.id), ["b"]);
});

test("kinds and contents are multi-select (any of)", () => {
  const items = sample();
  const k = f.applyFilters(items, { ...f.emptyFilters(), kinds: ["follow_up"] });
  assert.deepEqual(k.map((i) => i.message.id), ["c"]);
  const c = f.applyFilters(items, { ...f.emptyFilters(), contents: ["praise", "short"] });
  assert.deepEqual(c.map((i) => i.message.id).sort(), ["b", "d"]);
});

test("filters by post and by person", () => {
  const items = sample();
  assert.deepEqual(
    f.applyFilters(items, { ...f.emptyFilters(), post: "tiktok:p2" }).map((i) => i.message.id),
    ["d"],
  );
  assert.deepEqual(
    f.applyFilters(items, { ...f.emptyFilters(), user: "tiktok:ana_demo" }).map((i) => i.message.id),
    ["a", "c"],
  );
});

test("the same handle on two platforms is two different people", () => {
  const items = [withMsg("x", { user: "same" }), withMsg("y", { user: "same" }, { platform: "youtube" })];
  assert.equal(f.applyFilters(items, { ...f.emptyFilters(), user: "tiktok:same" }).length, 1);
  assert.equal(f.repeaterKeys(items).size, 0);
});

test("repeaters are people with two or more pending messages", () => {
  const items = sample();
  assert.deepEqual([...f.repeaterKeys(items)], ["tiktok:ana_demo"]);
  const out = f.applyFilters(items, { ...f.emptyFilters(), repeatersOnly: true });
  assert.deepEqual(out.map((i) => i.message.id), ["a", "c"]);
});

test("search ignores accents and case, needs every word, looks at user and parent text", () => {
  const items = sample();
  const ids = (q) => f.applyFilters(items, { ...f.emptyFilters(), query: q }).map((i) => i.message.id);
  assert.deepEqual(ids("CUANDO sale"), ["a"]);
  assert.deepEqual(ids("beto"), ["b"]);
  assert.deepEqual(ids("ana"), ["a", "c"], "user handle and parent text both count");
  assert.deepEqual(ids("sale genial"), [], "every word must match");
  assert.deepEqual(ids("   "), ["b", "d", "a", "c"]);
});

test("facet counts ignore their own dimension but respect the others", () => {
  const items = sample();
  const none = f.emptyFilters();
  assert.deepEqual([...f.facetCounts(items, none, "platform")].sort(), [["tiktok", 3], ["youtube", 1]]);
  // Picking "praise" must not hide the other contents from the content chips.
  const picked = { ...none, contents: ["praise"] };
  assert.equal(f.facetCounts(items, picked, "content").get("short"), 1);
  // ...but it does narrow the platform chips.
  assert.deepEqual([...f.facetCounts(items, picked, "platform")], [["youtube", 1]]);
  // The query narrows every facet.
  const q = { ...none, query: "parte" };
  assert.deepEqual([...f.facetCounts(items, q, "kind")], [["new", 1]]);
});

test("isFiltered and toggle", () => {
  assert.equal(f.isFiltered(f.emptyFilters()), false);
  assert.equal(f.isFiltered({ ...f.emptyFilters(), sort: "likes" }), false, "sorting is not filtering");
  assert.equal(f.isFiltered({ ...f.emptyFilters(), query: "x" }), true);
  assert.equal(f.isFiltered({ ...f.emptyFilters(), repeatersOnly: true }), true);
  assert.deepEqual(f.toggle(["a"], "b"), ["a", "b"]);
  assert.deepEqual(f.toggle(["a", "b"], "a"), ["b"]);
});
