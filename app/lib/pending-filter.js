"use strict";

// Filters, search and sorting of the "unanswered" list. Pure functions over the
// items the Rust core already classified (kind, content, platform): the front end
// never decides what is unanswered or what a comment is about, it only narrows
// down what to show. Loaded as a classic script before pending-view.js and also
// exported as a CommonJS module so Node can test it (pending-filter.test.js).

const personKey = (item) => `${item.platform}:${item.message.user}`;
const postKey = (item) => `${item.platform}:${item.post_id}`;

// Lowercase, no accents, so "Cuándo" finds "cuando" and "ÁNA" finds "ana".
function fold(text) {
  return String(text ?? "")
    .toLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "");
}

function emptyFilters() {
  return {
    platform: "all", // all | youtube | tiktok
    kinds: [], // new | follow_up | reply_to_mine (empty = any)
    contents: [], // sticker | only_emojis | ... (empty = any)
    post: null, // "platform:post_id"
    user: null, // "platform:user"
    query: "",
    repeatersOnly: false,
    sort: "new", // new | old | likes
  };
}

// People with two or more pending messages, as a Set of person keys.
function repeaterKeys(items) {
  const counts = new Map();
  for (const it of items) counts.set(personKey(it), (counts.get(personKey(it)) ?? 0) + 1);
  return new Set([...counts].filter(([, n]) => n >= 2).map(([k]) => k));
}

function matchesQuery(item, query) {
  const q = fold(query).trim();
  if (!q) return true;
  const hay = fold(
    [
      item.message.text,
      item.message.user,
      item.message.display_name,
      item.root_text ?? "",
    ].join("\n"),
  );
  // Every word must appear (in any order): "gracias parte" narrows, not widens.
  return q.split(/\s+/).every((word) => hay.includes(word));
}

// Does the item pass every filter except the ones named in `skip`? Skipping a
// dimension is how the chips show "how many would I get if I picked this".
function passes(item, f, repeaters, skip = []) {
  if (!skip.includes("platform") && f.platform !== "all" && item.platform !== f.platform) {
    return false;
  }
  if (!skip.includes("kinds") && f.kinds.length && !f.kinds.includes(item.kind)) return false;
  if (!skip.includes("contents") && f.contents.length && !f.contents.includes(item.content)) {
    return false;
  }
  if (!skip.includes("post") && f.post && postKey(item) !== f.post) return false;
  if (!skip.includes("user") && f.user && personKey(item) !== f.user) return false;
  if (!skip.includes("repeatersOnly") && f.repeatersOnly && !repeaters.has(personKey(item))) {
    return false;
  }
  return matchesQuery(item, f.query);
}

function sortItems(items, mode) {
  const byDate = (a, b) =>
    Date.parse(b.message.published_at) - Date.parse(a.message.published_at) ||
    a.message.id.localeCompare(b.message.id);
  const out = [...items];
  if (mode === "old") out.sort((a, b) => -byDate(a, b));
  else if (mode === "likes") out.sort((a, b) => b.message.likes - a.message.likes || byDate(a, b));
  else out.sort(byDate);
  return out;
}

function applyFilters(items, f, repeaters = repeaterKeys(items)) {
  return sortItems(
    items.filter((it) => passes(it, f, repeaters)),
    f.sort,
  );
}

// Counts per value of one dimension ("platform", "kind", "content", "post"),
// with every OTHER filter applied and this dimension's own filter ignored.
function facetCounts(items, f, dimension, repeaters = repeaterKeys(items)) {
  const skip = { platform: "platform", kind: "kinds", content: "contents", post: "post" }[
    dimension
  ];
  const keyOf = {
    platform: (it) => it.platform,
    kind: (it) => it.kind,
    content: (it) => it.content,
    post: postKey,
  }[dimension];
  const counts = new Map();
  for (const it of items) {
    if (!passes(it, f, repeaters, [skip])) continue;
    counts.set(keyOf(it), (counts.get(keyOf(it)) ?? 0) + 1);
  }
  return counts;
}

function isFiltered(f) {
  const base = emptyFilters();
  return (
    f.platform !== base.platform ||
    f.kinds.length > 0 ||
    f.contents.length > 0 ||
    f.post !== null ||
    f.user !== null ||
    f.query.trim() !== "" ||
    f.repeatersOnly
  );
}

// Adds or removes a value from a multi-select list, returning a new list.
function toggle(list, value) {
  return list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    personKey,
    postKey,
    fold,
    emptyFilters,
    repeaterKeys,
    matchesQuery,
    sortItems,
    applyFilters,
    facetCounts,
    isFiltered,
    toggle,
  };
}
