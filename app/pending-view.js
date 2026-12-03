"use strict";

// "Sin responder" screen: sources (TikTok file, YouTube API), filters, search and
// the list. The Rust core decides what is unanswered and how each message is
// classified; this file only shows it and narrows it down (lib/pending-filter.js).
// Loaded after main.js: it reuses `invoke`, `$`, `escapeHtml` and `render` from there.

const KIND_LABELS = {
  new: "Comentario nuevo",
  follow_up: "Te contestó después de tu respuesta",
  reply_to_mine: "Respuesta a un comentario tuyo",
};

const CONTENT_LABELS = {
  sticker: "Sticker / GIF / imagen",
  only_emojis: "Solo emojis",
  first_second: "Primero / segundo",
  ships: "Pide parejas",
  asks_more: "Pide más / cuándo sale",
  praise: "Elogio / risa / gracias",
  short: "Corto (≤12)",
  opinion: "Opinión / duda / pregunta",
};

const PLATFORM_LABELS = { youtube: "YouTube", tiktok: "TikTok" };
const PAGE_SIZE = 100;
const STORAGE_KEYS = { tiktokPath: "ch.tiktokPath", channel: "ch.ytChannel", pages: "ch.ytPages" };

const pv = {
  view: null,
  filters: emptyFilters(),
  shown: PAGE_SIZE,
  repeaters: new Set(),
  perPerson: new Map(),
  rankPlatform: "all",
  el: {
    ttPath: $("tt-path"),
    ttImport: $("tt-import"),
    ttFile: $("tt-file"),
    ytChannel: $("yt-channel"),
    ytPages: $("yt-pages"),
    ytLoad: $("yt-load"),
    demo: $("cm-demo"),
    status: $("cm-status"),
    empty: $("pend-empty"),
    main: $("pend-main"),
    total: $("pend-total"),
    people: $("pend-people"),
    posts: $("pend-posts"),
    sources: $("pend-sources"),
    fPlatform: $("f-platform"),
    fQuery: $("f-query"),
    fSort: $("f-sort"),
    fKind: $("f-kind"),
    fContent: $("f-content"),
    fPost: $("f-post"),
    fRepeaters: $("f-repeaters"),
    fUser: $("f-user"),
    fClear: $("f-clear"),
    count: $("list-count"),
    list: $("pend-list"),
    more: $("pend-more"),
    tabN: $("tab-pending-n"),
    rPlatform: $("r-platform"),
  },
};

// ---------- storage (only per-viewer conveniences; never the API key) ----------

function remember(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* private window or blocked storage: the screen works without it */
  }
}

function recall(key) {
  try {
    return localStorage.getItem(key) ?? "";
  } catch {
    return "";
  }
}

// ---------- formatting ----------

function fmtWhen(iso) {
  const d = new Date(iso);
  const sameYear = d.getFullYear() === new Date().getFullYear();
  return d.toLocaleString("es-AR", {
    day: "numeric",
    month: "short",
    ...(sameYear ? {} : { year: "numeric" }),
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

const clip = (text, max) => {
  const t = String(text ?? "").replace(/\s+/g, " ").trim();
  return t.length > max ? `${t.slice(0, max - 1)}…` : t;
};

// Posts without a description (some TikTok posts) still need a readable label.
const postFallback = (id) => `Publicación sin título (${String(id).slice(-6)})`;

function avatarHue(key) {
  let h = 0;
  for (const ch of key) h = (h * 31 + ch.codePointAt(0)) % 360;
  return h;
}

const personName = (m) => m.display_name || `@${m.user}`;

function setStatus2(msg, kind) {
  pv.el.status.textContent = msg || "";
  if (kind) pv.el.status.dataset.kind = kind;
  else delete pv.el.status.dataset.kind;
}

function busy2(on) {
  for (const b of [pv.el.ttImport, pv.el.ytLoad, pv.el.demo]) b.disabled = on;
}

// ---------- chips ----------

function chip({ label, count, on, onClick, title, dim }) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "fchip";
  if (dim) b.classList.add("fchip--dim");
  b.setAttribute("aria-pressed", on ? "true" : "false");
  if (title) b.title = title;
  b.innerHTML = `<span>${escapeHtml(label)}</span><span class="fchip__n">${count}</span>`;
  b.addEventListener("click", onClick);
  return b;
}

function renderChips(container, specs) {
  container.replaceChildren(...specs.map(chip));
}

// ---------- rendering ----------

function renderHeader() {
  const s = pv.view.summary;
  pv.el.total.textContent = s.total;
  pv.el.people.textContent = s.people;
  pv.el.posts.textContent = s.posts;
  pv.el.tabN.textContent = s.total;
  pv.el.tabN.hidden = s.total === 0;
  pv.el.sources.innerHTML = pv.view.sources
    .map((src) => {
      const when = fmtWhen(src.downloaded_at ?? src.loaded_at);
      const verb = src.downloaded_at ? "bajado" : "leído";
      const origin = src.origin === "demo" ? "datos de ejemplo" : clip(src.origin, 24);
      const partial = src.incomplete
        ? `<span class="srcs__warn" title="${escapeHtml(src.reason ?? "")}">parcial</span>`
        : "";
      return `<li class="srcs__item"><span class="plat plat--${src.platform}">${PLATFORM_LABELS[src.platform]}</span>
        <span>${escapeHtml(origin)} · ${verb} ${escapeHtml(when)}</span>${partial}</li>`;
    })
    .join("");
}

function renderFilters() {
  const items = pv.view.items;
  const f = pv.filters;
  const rep = pv.repeaters;

  // Platform
  const plat = facetCounts(items, f, "platform", rep);
  const platTotal = [...plat.values()].reduce((a, b) => a + b, 0);
  const platSpecs = [
    { id: "all", label: "Todas", count: platTotal },
    ...pv.view.summary.by_platform.map((t) => ({
      id: t.key,
      label: PLATFORM_LABELS[t.key],
      count: plat.get(t.key) ?? 0,
    })),
  ];
  renderChips(
    pv.el.fPlatform,
    platSpecs.map((p) => ({
      label: p.label,
      count: p.count,
      on: f.platform === p.id,
      dim: p.count === 0 && f.platform !== p.id,
      onClick: () => update({ platform: p.id }),
    })),
  );

  // Kind and content
  const kinds = facetCounts(items, f, "kind", rep);
  renderChips(
    pv.el.fKind,
    Object.keys(KIND_LABELS).map((k) => ({
      label: KIND_LABELS[k],
      count: kinds.get(k) ?? 0,
      on: f.kinds.includes(k),
      dim: !kinds.get(k) && !f.kinds.includes(k),
      onClick: () => update({ kinds: toggle(f.kinds, k) }),
    })),
  );
  const contents = facetCounts(items, f, "content", rep);
  renderChips(
    pv.el.fContent,
    Object.keys(CONTENT_LABELS).map((k) => ({
      label: CONTENT_LABELS[k],
      count: contents.get(k) ?? 0,
      on: f.contents.includes(k),
      dim: !contents.get(k) && !f.contents.includes(k),
      onClick: () => update({ contents: toggle(f.contents, k) }),
    })),
  );

  // Video
  const posts = facetCounts(items, f, "post", rep);
  const total = [...posts.values()].reduce((a, b) => a + b, 0);
  const options = [`<option value="">Todos los videos (${total})</option>`];
  for (const p of pv.view.summary.by_post) {
    const key = `${p.platform}:${p.post_id}`;
    const n = posts.get(key) ?? 0;
    if (n === 0 && f.post !== key) continue;
    const title = clip(p.title, 58) || postFallback(p.post_id);
    options.push(
      `<option value="${escapeHtml(key)}"${f.post === key ? " selected" : ""}>[${PLATFORM_LABELS[p.platform]}] ${escapeHtml(title)} (${n})</option>`,
    );
  }
  pv.el.fPost.innerHTML = options.join("");

  pv.el.fRepeaters.setAttribute("aria-pressed", f.repeatersOnly ? "true" : "false");
  pv.el.fRepeaters.textContent = `Solo repetidores (${rep.size})`;
  pv.el.fSort.value = f.sort;

  if (f.user) {
    const who = items.find((it) => personKey(it) === f.user);
    pv.el.fUser.hidden = false;
    pv.el.fUser.innerHTML = `Solo mensajes de <strong>${escapeHtml(who ? personName(who.message) : f.user)}</strong>
      <button type="button" class="linkbtn" id="f-user-x">quitar</button>`;
    $("f-user-x").addEventListener("click", () => update({ user: null }));
  } else {
    pv.el.fUser.hidden = true;
  }
}

function cardHtml(it) {
  const m = it.message;
  const key = personKey(it);
  const n = pv.perPerson.get(key) ?? 1;
  const hue = avatarHue(key);
  const initials = escapeHtml(personName(m).replace(/^@/, "").slice(0, 2).toUpperCase());
  const post = pv.view.summary.by_post.find((p) => p.platform === it.platform && p.post_id === it.post_id);
  const ctx = [];
  if (it.root_text) ctx.push(`<span class="pcard__ctx-lbl">En el comentario:</span> ${escapeHtml(clip(it.root_text, 140))}`);
  if (it.my_last_reply) ctx.push(`<span class="pcard__ctx-lbl">Tu respuesta:</span> ${escapeHtml(clip(it.my_last_reply, 140))}`);
  const text = m.text.trim() === "" ? "[sin texto]" : m.text;
  return `<li class="pcard">
    <div class="pcard__avatar" style="--h:${hue}" aria-hidden="true">${initials}</div>
    <div class="pcard__body">
      <div class="pcard__meta">
        <strong class="pcard__name">${escapeHtml(personName(m))}</strong>
        <span class="pcard__handle">@${escapeHtml(m.user)}</span>
        <span class="plat plat--${it.platform}">${PLATFORM_LABELS[it.platform]}</span>
        <span class="pcard__when">${escapeHtml(fmtWhen(m.published_at))}</span>
        ${m.likes ? `<span class="pcard__likes" title="Likes">♥ ${m.likes}</span>` : ""}
        ${n >= 2 ? `<button type="button" class="pcard__rep" data-user="${escapeHtml(key)}" title="Ver solo sus mensajes">${n} pendientes</button>` : ""}
      </div>
      <p class="pcard__text">${escapeHtml(text)}</p>
      ${ctx.length ? `<p class="pcard__ctx">${ctx.join("<br />")}</p>` : ""}
      <div class="pcard__tags">
        <span class="badge badge--${it.kind}">${KIND_LABELS[it.kind]}</span>
        <span class="badge badge--content">${CONTENT_LABELS[it.content]}</span>
        <span class="pcard__post" title="${escapeHtml(post?.title ?? "")}">${escapeHtml(clip(post?.title, 70) || postFallback(it.post_id))}</span>
      </div>
    </div>
  </li>`;
}

function renderList() {
  const f = pv.filters;
  const visible = applyFilters(pv.view.items, f, pv.repeaters);
  const shown = visible.slice(0, pv.shown);
  pv.el.list.innerHTML = shown.length
    ? shown.map(cardHtml).join("")
    : `<li class="plist__none">Ningún mensaje coincide con estos filtros.</li>`;
  const all = pv.view.items.length;
  pv.el.count.textContent =
    visible.length === all
      ? `${all} mensajes sin responder`
      : `${visible.length} de ${all} mensajes sin responder`;
  pv.el.fClear.hidden = !isFiltered(f);
  pv.el.more.hidden = visible.length <= pv.shown;
  if (!pv.el.more.hidden) {
    pv.el.more.textContent = `Mostrar ${Math.min(PAGE_SIZE, visible.length - pv.shown)} más`;
  }
}

function renderAll() {
  const has = pv.view && pv.view.sources.length > 0;
  pv.el.empty.hidden = has;
  pv.el.main.hidden = !has;
  if (!has) return;
  renderHeader();
  renderFilters();
  renderList();
}

function update(patch) {
  pv.filters = { ...pv.filters, ...patch };
  pv.shown = PAGE_SIZE;
  renderFilters();
  renderList();
}

// ---------- loading ----------

function setView(view) {
  pv.view = view;
  pv.repeaters = repeaterKeys(view.items);
  pv.perPerson = new Map();
  for (const it of view.items) {
    pv.perPerson.set(personKey(it), (pv.perPerson.get(personKey(it)) ?? 0) + 1);
  }
  // A filter pointing at something that no longer exists would show an empty list.
  const posts = new Set(view.summary.by_post.map((p) => `${p.platform}:${p.post_id}`));
  if (pv.filters.post && !posts.has(pv.filters.post)) pv.filters.post = null;
  if (pv.filters.user && !pv.perPerson.has(pv.filters.user)) pv.filters.user = null;
  pv.shown = PAGE_SIZE;
  renderAll();
  refreshRanking();
}

function summaryText(view) {
  const s = view.summary;
  const parts = s.by_platform.map((t) => `${t.count} de ${PLATFORM_LABELS[t.key]}`);
  return `${s.total} sin responder (${parts.join(", ")}) de ${s.people} personas.`;
}

async function runLoad(task, doing) {
  busy2(true);
  setStatus2(doing);
  try {
    const view = await task();
    setView(view);
    const partial = view.sources.find((x) => x.incomplete);
    if (partial) {
      setStatus2(`Parcial (${partial.reason ?? "se cortó"}). ${summaryText(view)}`, "error");
    } else {
      setStatus2(summaryText(view));
    }
    return true;
  } catch (err) {
    setStatus2(String(err), "error");
    return false;
  } finally {
    busy2(false);
  }
}

async function importTiktok() {
  const path = pv.el.ttPath.value.trim();
  if (!path) return setStatus2("Pegá la ruta del tiktok.json o elegí el archivo.", "error");
  const ok = await runLoad(() => invoke("import_tiktok_path", { path }), "Leyendo el archivo de TikTok…");
  if (ok) remember(STORAGE_KEYS.tiktokPath, path);
}

async function pickTiktokFile() {
  const file = pv.el.ttFile.files?.[0];
  if (!file) return;
  const text = await file.text();
  await runLoad(
    () => invoke("import_tiktok_text", { text, name: file.name }),
    "Leyendo el archivo de TikTok…",
  );
  pv.el.ttFile.value = "";
}

async function loadYoutube() {
  const channelId = pv.el.ytChannel.value.trim();
  const apiKey = $("apikey").value.trim();
  const pages = Number.parseInt(pv.el.ytPages.value, 10) || 30;
  if (!channelId) return setStatus2("Pegá el ID del canal de YouTube (empieza con UC).", "error");
  if (!apiKey) return setStatus2("Falta la API key de YouTube Data v3.", "error");
  remember(STORAGE_KEYS.channel, channelId);
  remember(STORAGE_KEYS.pages, String(pages));
  await runLoad(
    () => invoke("load_youtube_community", { channelId, apiKey, maxPages: pages }),
    "Leyendo los comentarios de YouTube…",
  );
}

async function loadDemo() {
  await runLoad(() => invoke("load_community_demo"), "Cargando datos de ejemplo…");
}

// ---------- ranking tab (existing rankings, now over both platforms) ----------

function renderRankPlatforms() {
  const sources = pv.view?.sources ?? [];
  const specs = [
    { id: "all", label: "Todas" },
    ...sources.map((s) => ({ id: s.platform, label: PLATFORM_LABELS[s.platform] })),
  ];
  renderChips(
    pv.el.rPlatform,
    specs.map((p) => ({
      label: p.label,
      count: p.id === "all" ? sources.reduce((a, s) => a + s.threads, 0) : sources.find((s) => s.platform === p.id).threads,
      on: pv.rankPlatform === p.id,
      title: "Hilos cargados",
      onClick: () => {
        pv.rankPlatform = p.id;
        refreshRanking();
      },
    })),
  );
}

async function refreshRanking() {
  if (!invoke || !pv.view || pv.view.sources.length === 0) return;
  if (!sources().some((s) => s.platform === pv.rankPlatform) && pv.rankPlatform !== "all") {
    pv.rankPlatform = "all";
  }
  renderRankPlatforms();
  try {
    const platform = pv.rankPlatform === "all" ? null : pv.rankPlatform;
    render(await invoke("community_ranking", { platform }));
  } catch (err) {
    setStatus2(String(err), "error");
  }
}

const sources = () => pv.view?.sources ?? [];

// ---------- tabs ----------

function showTab(name) {
  for (const btn of document.querySelectorAll(".tabs__btn")) {
    btn.setAttribute("aria-selected", btn.dataset.tab === name ? "true" : "false");
  }
  for (const pane of ["pending", "community", "tools"]) {
    $(`pane-${pane}`).hidden = pane !== name;
  }
}

// ---------- wiring ----------

for (const btn of document.querySelectorAll(".tabs__btn")) {
  btn.addEventListener("click", () => showTab(btn.dataset.tab));
}
pv.el.ttImport.addEventListener("click", importTiktok);
pv.el.ttPath.addEventListener("keydown", (e) => {
  if (e.key === "Enter") importTiktok();
});
pv.el.ttFile.addEventListener("change", pickTiktokFile);
pv.el.ytLoad.addEventListener("click", loadYoutube);
pv.el.demo.addEventListener("click", loadDemo);
pv.el.fQuery.addEventListener("input", () => update({ query: pv.el.fQuery.value }));
pv.el.fSort.addEventListener("change", () => update({ sort: pv.el.fSort.value }));
pv.el.fPost.addEventListener("change", () => update({ post: pv.el.fPost.value || null }));
pv.el.fRepeaters.addEventListener("click", () => update({ repeatersOnly: !pv.filters.repeatersOnly }));
pv.el.fClear.addEventListener("click", () => {
  pv.el.fQuery.value = "";
  update({ ...emptyFilters(), sort: pv.filters.sort });
});
pv.el.more.addEventListener("click", () => {
  pv.shown += PAGE_SIZE;
  renderList();
});
pv.el.list.addEventListener("click", (e) => {
  const btn = e.target.closest(".pcard__rep");
  if (btn) update({ user: btn.dataset.user });
});

// ---------- start ----------

async function startPending() {
  pv.el.ttPath.value = recall(STORAGE_KEYS.tiktokPath);
  pv.el.ytChannel.value = recall(STORAGE_KEYS.channel);
  const pages = recall(STORAGE_KEYS.pages);
  if (pages) pv.el.ytPages.value = pages;
  if (!invoke) {
    for (const b of [pv.el.ttImport, pv.el.ytLoad, pv.el.demo]) b.disabled = true;
    return;
  }
  try {
    // The backend keeps what was loaded: a reload of the page does not lose it.
    const view = await invoke("community_view");
    if (view.sources.length) return setView(view);
  } catch (err) {
    setStatus2(String(err), "error");
  }
  // First run of this session: read the TikTok file used last time, if any.
  if (pv.el.ttPath.value.trim()) {
    await runLoad(
      () => invoke("import_tiktok_path", { path: pv.el.ttPath.value.trim() }),
      "Leyendo el archivo de TikTok de la última vez…",
    );
  }
}
startPending();
