"use strict";

// Local sources: a command per platform (kept in a local file, never in the repo)
// that downloads the comments. This file lists them, asks for the confirmation of
// the exact command, runs them in the background and follows their output.
// Loaded after pending-view.js: it reuses `invoke`, `$`, `setView`, `setStatus2`
// and the helpers of lib/source-form.js. Everything else lives inside this function:
// a classic script shares its top-level names with every other one, and a second
// `openModal` here once replaced the cost gate's.

(function sourcesView() {
  const sv = {
    overview: { sources: [], config_path: "", error: null },
    logs: { youtube: [], tiktok: [] },
    logPlatform: null,
    modal: { mode: "edit", platform: "tiktok", fingerprint: "" },
    previewTimer: null,
    lastFocus: null,
    el: {
      list: $("ext-list"),
      empty: $("ext-empty"),
      config: $("ext-config"),
      log: $("src-log"),
      logTitle: $("src-log-title"),
      logState: $("src-log-state"),
      logPre: $("src-log-pre"),
      logCancel: $("src-log-cancel"),
      logClose: $("src-log-close"),
      modal: $("ext-modal"),
      card: document.querySelector("#ext-modal .modal__card"),
      title: $("ext-title"),
      intro: $("ext-intro"),
      form: $("ext-form"),
      platform: $("ext-platform"),
      label: $("ext-label"),
      program: $("ext-program"),
      args: $("ext-args"),
      cwd: $("ext-cwd"),
      output: $("ext-output"),
      format: $("ext-format"),
      timeout: $("ext-timeout"),
      preview: $("ext-preview"),
      error: $("ext-error"),
      remove: $("ext-remove"),
      cancel: $("ext-cancel"),
      save: $("ext-save"),
    },
  };

  const SRC_PLATFORM_NAMES = { youtube: "YouTube", tiktok: "TikTok" };

  // ---------- list ----------

  const sourceOf = (platform) => sv.overview.sources.find((s) => s.platform === platform);

  function renderList() {
    const { sources, error } = sv.overview;
    sv.el.empty.hidden = sources.length > 0 || Boolean(error);
    const rows = sources.map((s) => {
      const running = isRunning(s.state);
      // A command that was edited and not confirmed again says so, not the result
      // of the command it replaced.
      const text = !s.confirmed && !running ? "sin confirmar" : stateText(s.state);
      const bad = ["failed", "error", "timed_out"].includes(s.state.state);
      return `<li class="extsrc__item" data-platform="${escapeHtml(s.platform)}">
        <div class="extsrc__row">
          <span class="plat plat--${escapeHtml(s.platform)}">${escapeHtml(SRC_PLATFORM_NAMES[s.platform])}</span>
          <span class="extsrc__label">${escapeHtml(s.label)}</span>
        </div>
        <div class="extsrc__row">
          <span class="extsrc__state${bad ? " extsrc__state--bad" : ""}">${escapeHtml(
            text || "lista",
          )}</span>
          <span class="srclog__spacer"></span>
          ${running ? `<button type="button" class="linkbtn" data-act="cancel">Cancelar</button>` : ""}
          ${running ? `<button type="button" class="linkbtn" data-act="log">Ver salida</button>` : ""}
          <button type="button" class="btn extsrc__btn" data-act="run"${running ? " disabled" : ""}>Actualizar</button>
        </div>
      </li>`;
    });
    const err = error
      ? `<li class="extsrc__error" role="alert">${escapeHtml(error)}<br /><span class="panel__hint">${escapeHtml(sv.overview.config_path)}</span></li>`
      : "";
    sv.el.list.innerHTML = err + rows.join("");
  }

  async function refreshOverview() {
    if (!invoke) return;
    try {
      sv.overview = await invoke("list_external_sources");
    } catch (err) {
      sv.overview = { sources: [], config_path: "", error: String(err) };
    }
    renderList();
  }

  // ---------- output panel ----------

  function showLog(platform) {
    sv.logPlatform = platform;
    const src = sourceOf(platform);
    sv.el.log.hidden = false;
    sv.el.logTitle.textContent = src ? src.label : SRC_PLATFORM_NAMES[platform];
    renderLogState();
    sv.el.logPre.replaceChildren(...sv.logs[platform].map(logNode));
    sv.el.logPre.scrollTop = sv.el.logPre.scrollHeight;
  }

  function logNode(line) {
    const div = document.createElement("div");
    div.className = `srclog__line srclog__line--${line.stream}`;
    div.textContent = line.text; // textContent: the output of a command is not trusted
    return div;
  }

  function renderLogState() {
    const src = sourceOf(sv.logPlatform);
    const state = src?.state;
    sv.el.logState.textContent = stateText(state);
    sv.el.logState.dataset.state = state?.state ?? "idle";
    sv.el.logCancel.hidden = !isRunning(state);
  }

  function addLine(platform, line) {
    pushLine(sv.logs[platform], line);
    if (sv.logPlatform !== platform) return;
    const pre = sv.el.logPre;
    const atEnd = pre.scrollHeight - pre.scrollTop - pre.clientHeight < 40;
    pre.appendChild(logNode(line));
    while (pre.childElementCount > LOG_CAP) pre.firstElementChild.remove();
    if (atEnd) pre.scrollTop = pre.scrollHeight;
  }

  // ---------- running ----------

  async function runSource(platform) {
    const src = sourceOf(platform);
    if (!src) return;
    if (!src.confirmed) return openModal("confirm", platform);
    sv.logs[platform] = [];
    showLog(platform);
    try {
      await invoke("run_external_source", { platform });
    } catch (err) {
      setStatus2(String(err), "error");
    }
  }

  async function cancelSource(platform) {
    try {
      await invoke("cancel_external_source", { platform });
    } catch (err) {
      setStatus2(String(err), "error");
    }
  }

  async function onStatus(payload) {
    const { platform } = payload;
    const state = { ...payload };
    delete state.platform;
    const src = sourceOf(platform);
    if (src) src.state = state;
    renderList();
    if (sv.logPlatform === platform) renderLogState();
    if (state.state === "succeeded") {
      try {
        const view = await invoke("community_view");
        setView(view);
        setStatus2(`${SRC_PLATFORM_NAMES[platform]} actualizado. ${summaryText(view)}`);
      } catch (err) {
        setStatus2(String(err), "error");
      }
    } else if (["failed", "error", "timed_out"].includes(state.state)) {
      setStatus2(`${SRC_PLATFORM_NAMES[platform]}: ${stateText(state)}. Mirá la salida.`, "error");
    }
  }

  // ---------- modal ----------

  function readForm() {
    return formToSource({
      platform: sv.el.platform.value,
      label: sv.el.label.value,
      program: sv.el.program.value,
      args: sv.el.args.value,
      cwd: sv.el.cwd.value,
      output: sv.el.output.value,
      format: sv.el.format.value,
      timeout: sv.el.timeout.value,
    });
  }

  function fillForm(src) {
    const v = sourceToForm(src);
    sv.el.platform.value = v.platform;
    sv.el.label.value = v.label;
    sv.el.program.value = v.program;
    sv.el.args.value = v.args;
    sv.el.cwd.value = v.cwd;
    sv.el.output.value = v.output;
    sv.el.format.value = v.format;
    sv.el.timeout.value = v.timeout;
  }

  function emptyForm(platform) {
    fillForm({ platform, program: "", output: "", format: platform === "tiktok" ? "tiktok" : "common" });
  }

  function setFormDisabled(disabled) {
    for (const el of sv.el.form.querySelectorAll("input, select, textarea")) el.disabled = disabled;
  }

  async function refreshPreview() {
    const source = readForm();
    try {
      const p = await invoke("preview_external_source", { source });
      sv.modal.fingerprint = p.fingerprint;
      sv.el.preview.textContent = p.command;
      sv.el.error.textContent = p.error ?? "";
      sv.el.save.disabled = Boolean(p.error);
    } catch (err) {
      sv.el.error.textContent = String(err);
      sv.el.save.disabled = true;
    }
  }

  function schedulePreview() {
    clearTimeout(sv.previewTimer);
    sv.previewTimer = setTimeout(refreshPreview, 150);
  }

  async function openModal(mode, platform) {
    sv.lastFocus = document.activeElement;
    sv.modal = { mode, platform, fingerprint: "" };
    sv.el.error.textContent = "";
    const src = sourceOf(platform);
    sv.el.modal.hidden = false;
    if (mode === "confirm" && src) {
      sv.el.title.textContent = "Confirmá este comando";
      sv.el.intro.textContent =
        "Este comando todavía no está confirmado. Se va a ejecutar en tu computadora; revisalo antes de seguir.";
      sv.el.form.hidden = true;
      sv.el.remove.hidden = true;
      sv.el.preview.textContent = src.command;
      sv.modal.fingerprint = src.fingerprint;
      sv.el.save.textContent = "Confirmar y ejecutar";
      sv.el.save.disabled = false;
    } else {
      sv.el.title.textContent = "Fuente local";
      sv.el.intro.textContent =
        "Un comando de tu computadora que baja los comentarios y deja un archivo. Se guarda solo en esta máquina.";
      sv.el.form.hidden = false;
      setFormDisabled(false);
      sv.el.save.textContent = "Guardar y confirmar";
      if (src && src.source) fillForm(src.source);
      else emptyForm(platform);
      sv.el.remove.hidden = !src;
      await refreshPreview();
    }
    sv.el.card.focus();
  }

  function closeModal() {
    sv.el.modal.hidden = true;
    sv.lastFocus?.focus?.();
  }

  async function saveModal() {
    const { mode, platform } = sv.modal;
    try {
      if (mode === "edit") {
        const source = readForm();
        const preview = await invoke("preview_external_source", { source });
        if (preview.error) {
          sv.el.error.textContent = preview.error;
          return;
        }
        sv.overview = await invoke("save_external_source", { source });
        sv.overview = await invoke("confirm_external_source", {
          platform: source.platform,
          fingerprint: preview.fingerprint,
        });
        renderList();
        closeModal();
      } else {
        sv.overview = await invoke("confirm_external_source", {
          platform,
          fingerprint: sv.modal.fingerprint,
        });
        renderList();
        closeModal();
        await runSource(platform);
      }
    } catch (err) {
      sv.el.error.textContent = String(err);
    }
  }

  async function removeSource() {
    try {
      sv.overview = await invoke("remove_external_source", { platform: sv.modal.platform });
      renderList();
      closeModal();
    } catch (err) {
      sv.el.error.textContent = String(err);
    }
  }

  // ---------- wiring ----------

  sv.el.list.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    const platform = btn.closest(".extsrc__item").dataset.platform;
    if (btn.dataset.act === "run") runSource(platform);
    else if (btn.dataset.act === "cancel") cancelSource(platform);
    else if (btn.dataset.act === "log") showLog(platform);
  });
  sv.el.config.addEventListener("click", () => {
    const first = sv.overview.sources[0]?.platform ?? "tiktok";
    openModal("edit", first);
  });
  sv.el.platform.addEventListener("change", () => {
    const existing = sourceOf(sv.el.platform.value);
    sv.modal.platform = sv.el.platform.value;
    if (existing && existing.source) fillForm(existing.source);
    else emptyForm(sv.el.platform.value);
    sv.el.remove.hidden = !existing;
    refreshPreview();
  });
  for (const el of [sv.el.label, sv.el.program, sv.el.args, sv.el.cwd, sv.el.output, sv.el.format, sv.el.timeout]) {
    el.addEventListener("input", schedulePreview);
  }
  sv.el.save.addEventListener("click", saveModal);
  sv.el.remove.addEventListener("click", removeSource);
  sv.el.cancel.addEventListener("click", closeModal);
  sv.el.modal.addEventListener("click", (e) => {
    if (e.target === sv.el.modal) closeModal();
  });
  sv.el.modal.addEventListener("keydown", (e) => {
    if (e.key === "Escape") closeModal();
  });
  sv.el.logCancel.addEventListener("click", () => sv.logPlatform && cancelSource(sv.logPlatform));
  sv.el.logClose.addEventListener("click", () => {
    sv.el.log.hidden = true;
    sv.logPlatform = null;
  });

  async function startSources() {
    await refreshOverview();
    const listen = window.__TAURI__?.event?.listen;
    if (!listen) return;
    await listen("source-output", (e) => {
      const { platform, stream, text } = e.payload;
      addLine(platform, { stream, text });
    });
    await listen("source-status", (e) => onStatus(e.payload));
    // A run that was going on before this page loaded: show its output.
    for (const s of sv.overview.sources) {
      if (!isRunning(s.state)) continue;
      sv.logs[s.platform] = await invoke("external_log", { platform: s.platform });
      showLog(s.platform);
    }
  }
  startSources();
})();
