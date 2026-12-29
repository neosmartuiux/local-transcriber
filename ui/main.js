// Local Transcriber — frontend (plain JS, Tauri global API)
const T = window.__TAURI__;
const invoke = T.core.invoke;
const listen = T.event.listen;

const $ = (id) => document.getElementById(id);
const MEDIA_EXT = ["mp4","mkv","mov","webm","avi","wmv","flv","m4v","mpg","mpeg","ts","3gp",
                   "mp3","wav","m4a","aac","flac","ogg","opus","wma","aiff"];

const LANGS = [
  ["auto","Auto-detect"],["en","English"],["hi","Hindi"],["es","Spanish"],["fr","French"],["de","German"],
  ["it","Italian"],["pt","Portuguese"],["nl","Dutch"],["ru","Russian"],["uk","Ukrainian"],["pl","Polish"],
  ["tr","Turkish"],["ar","Arabic"],["fa","Persian"],["ur","Urdu"],["bn","Bengali"],["ta","Tamil"],
  ["te","Telugu"],["mr","Marathi"],["gu","Gujarati"],["kn","Kannada"],["ml","Malayalam"],["pa","Punjabi"],
  ["ne","Nepali"],["zh","Chinese"],["ja","Japanese"],["ko","Korean"],["vi","Vietnamese"],["th","Thai"],
  ["id","Indonesian"],["ms","Malay"],["tl","Tagalog"],["sv","Swedish"],["no","Norwegian"],["da","Danish"],
  ["fi","Finnish"],["el","Greek"],["he","Hebrew"],["cs","Czech"],["ro","Romanian"],["hu","Hungarian"],
  ["sw","Swahili"]
];

const TINY = "tinyasr";

const state = {
  tinyLangs: [],     // {code, name, enabled, downloaded, pack}
  jobs: [],          // {id, path, name, status, percent, segments:[], outputs:[], error}
  selected: null,
  running: false,
  cancelRequested: false,
  models: [],
  nextId: 1,
};

// ---------- helpers ----------
function toast(msg, isErr = false) {
  const t = $("toast");
  t.textContent = msg;
  t.classList.toggle("err", isErr);
  t.classList.remove("hidden");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => t.classList.add("hidden"), isErr ? 6000 : 3000);
}
function fmtTime(sec) {
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = Math.floor(sec % 60);
  const mm = String(m).padStart(2, "0"), ss = String(s).padStart(2, "0");
  return h ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}
function baseName(p) { return p.split(/[\\/]/).pop(); }
function esc(s) { return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c])); }
function settings() {
  return {
    model: $("model").value,
    language: $("language").value,
    translate: document.querySelector('input[name=task]:checked').value === "translate",
    formats: [...document.querySelectorAll(".checks input:checked")].map((c) => c.value),
    out_dir: $("outDir").value || null,
    use_gpu: $("useGpu").checked,
    library_folder: $("saveToLibrary").checked ? $("libraryFolder").value : null,
  };
}
function saveSettings() {
  try { localStorage.setItem("lt-settings", JSON.stringify(settings())); } catch {}
}
function loadSettings() {
  try {
    const s = JSON.parse(localStorage.getItem("lt-settings") || "null");
    if (!s) return;
    state.savedLanguage = s.language;
    document.querySelector(`input[name=task][value=${s.translate ? "translate" : "transcribe"}]`).checked = true;
    if (Array.isArray(s.formats)) document.querySelectorAll(".checks input").forEach((c) => (c.checked = s.formats.includes(c.value)));
    if (s.out_dir) $("outDir").value = s.out_dir;
    $("useGpu").checked = s.use_gpu !== false;
    $("saveToLibrary").checked = s.library_folder !== null;
    state.savedLibraryFolder = s.library_folder || "";
    state.savedModel = s.model;
  } catch {}
}

// ---------- models ----------
async function refreshModels(keep) {
  [state.models, state.tinyLangs] = await Promise.all([invoke("list_models"), invoke("tinyasr_languages")]);
  const sel = $("model");
  const current = keep || sel.value || state.savedModel;
  sel.innerHTML = state.models
    .map((m) => `<option value="${m.name}">${m.label} · ${m.size_mb >= 1000 ? (m.size_mb / 1000).toFixed(1) + " GB" : m.size_mb + " MB"}${m.downloaded ? " ✓" : ""}</option>`)
    .join("");
  const fallback = state.models.find((m) => m.downloaded)?.name || TINY;
  sel.value = state.models.some((m) => m.name === current) ? current : fallback;
  updateModelHint();
  renderTinyLangs();
  renderLanguages();
}
// The language menu follows the model: TinyASR and Whisper know different languages.
function renderLanguages() {
  const tiny = $("model").value === TINY;
  const sel = $("language");
  const want = sel.value || state.savedLanguage || "auto";
  const list = tiny
    ? [["auto", "Auto-detect"], ...state.tinyLangs.filter((l) => l.enabled || l.downloaded).map((l) => [l.code, l.name])]
    : LANGS;
  sel.innerHTML = list.map(([v, l]) => `<option value="${v}">${esc(l)}</option>`).join("");
  sel.value = list.some(([v]) => v === want) ? want : "auto";
  $("tinyLangs").classList.toggle("hidden", !tiny);
  $("useGpuLabel").textContent = tiny ? "Use GPU (Whisper models only)" : "Use GPU (Vulkan)";
}
function renderTinyLangs() {
  const on = state.tinyLangs.filter((l) => l.enabled);
  $("tinyLangsSummary").textContent = on.length > 3 ? `${on.length} languages` : on.map((l) => l.name).join(", ");
  $("tinyLangsList").innerHTML = state.tinyLangs
    .map((l) => `<label><input type="checkbox" value="${l.code}"${l.enabled ? " checked" : ""} /> ${esc(l.name)}${l.downloaded ? " ✓" : ""}</label>`)
    .join("");
}
async function changeTinyLangs() {
  const codes = [...document.querySelectorAll("#tinyLangsList input:checked")].map((c) => c.value);
  try { await invoke("set_tinyasr_languages", { codes }); }
  catch (e) { toast(String(e), true); }
  const top = $("tinyLangsList").scrollTop;
  await refreshModels(TINY);
  $("tinyLangsList").scrollTop = top;
}
function updateModelHint() {
  const m = state.models.find((x) => x.name === $("model").value);
  if (!m) return;
  $("modelHint").textContent = m.downloaded ? `Ready. ${m.note}` : `Not downloaded yet. ${m.note}`;
  $("downloadModel").classList.toggle("hidden", m.downloaded);
}
async function downloadModel() {
  const name = $("model").value;
  $("downloadModel").disabled = true;
  $("dlProgressWrap").classList.remove("hidden");
  try {
    await invoke("download_model", { name });
    toast("Model downloaded");
    await refreshModels(name);
  } catch (e) {
    toast(`Download failed: ${e}`, true);
  } finally {
    $("downloadModel").disabled = false;
    $("dlProgressWrap").classList.add("hidden");
    $("dlProgress").style.width = "0";
  }
}

// ---------- queue ----------
// items: paths, or {path, sub_dir} from expand_paths (sub_dir = subfolder inside an added folder)
function addFiles(items) {
  let added = 0;
  for (const it of items) {
    const p = typeof it === "string" ? it : it.path;
    const subDir = typeof it === "string" ? "" : it.sub_dir || "";
    const ext = p.split(".").pop().toLowerCase();
    if (!MEDIA_EXT.includes(ext)) continue;
    if (state.jobs.some((j) => j.path === p && j.status !== "done")) continue;
    state.jobs.push({ id: state.nextId++, path: p, subDir, name: baseName(p), status: "queued", percent: 0, segments: [], outputs: [] });
    added++;
  }
  if (!state.selected && state.jobs.length) state.selected = state.jobs[0].id;
  renderQueue();
  renderPreview();
  return added;
}
// Files and/or folders (folders are expanded recursively by the backend, in natural order).
async function addPaths(paths) {
  if (!paths?.length) return;
  let r;
  try { r = await invoke("expand_paths", { paths, recursive: true }); }
  catch (e) { toast(String(e), true); return; }
  const added = addFiles(r.files);
  if (!r.files.length) {
    toast(r.folders ? "No video or audio files in that folder." : "Those files don't look like video or audio.", true);
    return;
  }
  const dupes = r.files.length - added;
  let msg = added ? `Added ${added} file${added === 1 ? "" : "s"}` : "Nothing new to add";
  if (added && r.folders) msg += ` from ${r.folders} folder${r.folders === 1 ? "" : "s"}`;
  if (dupes) msg += ` · ${dupes} already queued`;
  if (r.skipped) msg += ` · ${r.skipped} non-media skipped`;
  if (r.truncated) msg += " · stopped at 5000 files";
  toast(msg);
}
function statusLabel(j) {
  switch (j.status) {
    case "queued": return "Waiting";
    case "running": return `${Math.round(j.percent)}%`;
    case "done": return "Done";
    case "cancelled": return "Cancelled";
    case "error": return "Failed";
  }
}
function renderQueue() {
  const q = $("queue");
  $("queueCount").textContent = state.jobs.length;
  if (!state.jobs.length) { q.innerHTML = '<li class="empty">No files yet.</li>'; return; }
  q.innerHTML = state.jobs.map((j) => `
    <li data-id="${j.id}" class="${j.id === state.selected ? "selected" : ""}" title="${esc(j.error || j.path)}">
      <span class="name">${esc(j.name)}</span>
      <span>
        <span class="status ${j.status}">${statusLabel(j)}</span>
        ${j.status === "running" ? "" : `<button class="x" data-remove="${j.id}" title="Remove">×</button>`}
      </span>
      <span class="path">${esc(j.path)}</span>
      ${j.status === "running" ? `<div class="mini"><div style="width:${j.percent}%"></div></div>` : ""}
    </li>`).join("");
}
function selectedJob() { return state.jobs.find((j) => j.id === state.selected); }
function renderPreview() {
  const j = selectedJob();
  const box = $("transcript");
  $("previewTitle").textContent = j ? j.name : "Live transcript";
  $("copyText").disabled = !(j && j.segments.length);
  $("openFolder").disabled = !(j && j.outputs.length);
  $("openInLibrary").disabled = !(j && j.libraryPath);
  if (!j) { box.innerHTML = '<p class="muted">Segments show up here while they\'re transcribed.</p>'; setProgress(0, "Idle"); return; }
  box.innerHTML = j.segments.length
    ? j.segments.map(segHtml).join("")
    : `<p class="muted">${j.status === "error" ? esc(j.error || "Failed") : "Nothing transcribed yet."}</p>`;
  setProgress(j.percent, j.stage || statusLabel(j));
}
function segHtml(s) { return `<div class="seg-line"><time>${fmtTime(s.start)}</time><span>${esc(s.text)}</span></div>`; }
function setProgress(pct, label) {
  $("jobProgress").style.width = `${pct}%`;
  $("stage").textContent = label;
}

// ---------- run ----------
async function startAll() {
  if (state.running) return;
  const s = settings();
  const model = state.models.find((m) => m.name === s.model);
  if (s.translate && s.model === TINY && !state.models.some((m) => m.name !== TINY && m.downloaded)) {
    toast("TinyASR can't translate. Pick a Whisper model and download it first.", true); return;
  }
  if (!model?.downloaded && !(s.translate && s.model === TINY)) { toast("Download the selected model first.", true); return; }
  if (!s.formats.length) { toast("Pick at least one output format.", true); return; }
  const pending = state.jobs.filter((j) => j.status === "queued" || j.status === "error" || j.status === "cancelled");
  if (!pending.length) { toast("Add some files first."); return; }
  saveSettings();
  state.running = true;
  state.cancelRequested = false;
  setRunningUi(true);

  for (const [i, j] of pending.entries()) {
    if (state.cancelRequested) break;
    $("batchProgress").textContent = pending.length > 1 ? `· file ${i + 1} of ${pending.length}` : "";
    Object.assign(j, { status: "running", percent: 0, segments: [], outputs: [], error: null, stage: "Starting…" });
    state.selected = j.id;
    renderQueue(); renderPreview();
    try {
      const res = await invoke("transcribe", { req: { id: j.id, path: j.path, sub_dir: j.subDir || null, ...s } });
      j.outputs = res.outputs;
      j.libraryPath = res.library_path || null;
      j.status = "done"; j.percent = 100;
      j.stage = `Done in ${fmtTime(res.elapsed)} · ${fmtTime(res.duration)} of audio · language: ${res.language}`;
    } catch (e) {
      const msg = String(e);
      if (msg.includes("Cancelled")) { j.status = "cancelled"; j.stage = "Cancelled"; }
      else { j.status = "error"; j.error = msg; j.stage = msg; toast(`${j.name}: ${msg}`, true); }
    }
    renderQueue(); renderPreview();
  }
  state.running = false;
  setRunningUi(false);
  $("batchProgress").textContent = "";
  const saved = pending.filter((j) => j.libraryPath).length;
  const failed = pending.filter((j) => j.status === "error").length;
  if (!state.cancelRequested) {
    let msg = pending.length > 1 ? `All done · ${pending.length - failed} of ${pending.length} transcribed` : "All done";
    if (failed) msg += ` · ${failed} failed`;
    if (saved) msg += ` · ${saved} saved to Library`;
    toast(msg, failed > 0);
  }
  if (saved && window.Lib) Lib.refresh();
}
function setRunningUi(on) {
  $("start").classList.toggle("hidden", on);
  $("cancel").classList.toggle("hidden", !on);
  for (const id of ["model", "language", "downloadModel", "pickOut", "resetOut", "useGpu", "saveToLibrary", "libraryFolder", "clearAll"]) $(id).disabled = on;
  document.querySelectorAll("#tinyLangsList input").forEach((c) => (c.disabled = on));
}

// ---------- events from Rust ----------
listen("job-progress", ({ payload }) => {
  const j = state.jobs.find((x) => x.id === payload.id);
  if (!j) return;
  j.percent = payload.percent;
  j.stage = payload.stage;
  renderQueue();
  if (j.id === state.selected) setProgress(j.percent, j.stage);
});
listen("job-segment", ({ payload }) => {
  const j = state.jobs.find((x) => x.id === payload.id);
  if (!j) return;
  j.segments.push(payload);
  if (j.id === state.selected) {
    const box = $("transcript");
    if (j.segments.length === 1) box.innerHTML = "";
    const atBottom = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
    box.insertAdjacentHTML("beforeend", segHtml(payload));
    if (atBottom) box.scrollTop = box.scrollHeight;
    $("copyText").disabled = false;
  }
});
listen("download-progress", ({ payload }) => {
  const pct = payload.total ? (payload.received / payload.total) * 100 : 0;
  $("dlProgress").style.width = `${pct}%`;
  $("modelHint").textContent = `Downloading… ${(payload.received / 1e6).toFixed(0)} / ${(payload.total / 1e6).toFixed(0)} MB`;
});

// ---------- wiring ----------
async function init() {
  loadSettings();
  await refreshModels();

  invoke("system_info").then((i) => {
    $("sysinfo").innerHTML = `GPU backend: <b>${i.gpu_backend}</b> · CPU threads: <b>${i.threads}</b><br>ffmpeg: <b>${i.ffmpeg ? "found" : "MISSING"}</b>`;
    if (!i.ffmpeg) toast("ffmpeg not found. Video decoding won't work.", true);
  });

  $("model").addEventListener("change", () => { updateModelHint(); renderLanguages(); saveSettings(); });
  $("tinyLangsList").addEventListener("change", changeTinyLangs);
  for (const el of document.querySelectorAll(".settings > :not(.langs) input, .settings select")) el.addEventListener("change", saveSettings);
  $("downloadModel").addEventListener("click", downloadModel);

  $("addFiles").addEventListener("click", async () => {
    const picked = await T.dialog.open({ multiple: true, filters: [{ name: "Video & audio", extensions: MEDIA_EXT }] });
    if (picked) addPaths(Array.isArray(picked) ? picked : [picked]);
  });
  $("addFolder").addEventListener("click", async () => {
    const picked = await T.dialog.open({ directory: true, multiple: true, title: "Add folder(s) of videos or audio" });
    if (picked) addPaths(Array.isArray(picked) ? picked : [picked]);
  });
  $("pickOut").addEventListener("click", async () => {
    const dir = await T.dialog.open({ directory: true });
    if (dir) { $("outDir").value = dir; saveSettings(); }
  });
  $("resetOut").addEventListener("click", () => { $("outDir").value = ""; saveSettings(); });

  $("queue").addEventListener("click", (e) => {
    const rm = e.target.closest("[data-remove]");
    if (rm) {
      const id = Number(rm.dataset.remove);
      state.jobs = state.jobs.filter((j) => j.id !== id);
      if (state.selected === id) state.selected = state.jobs[0]?.id ?? null;
      renderQueue(); renderPreview();
      return;
    }
    const li = e.target.closest("li[data-id]");
    if (li) { state.selected = Number(li.dataset.id); renderQueue(); renderPreview(); }
  });
  $("clearAll").addEventListener("click", async () => {
    if (state.running || !state.jobs.length) return;
    if (state.jobs.length > 3 && !(await Lib.ask({ title: "Clear the queue?", text: `Remove all ${state.jobs.length} files from the queue? (Nothing is deleted from disk.)`, ok: "Clear all" }))) return;
    state.jobs = []; state.selected = null;
    renderQueue(); renderPreview();
  });
  $("clearDone").addEventListener("click", () => {
    state.jobs = state.jobs.filter((j) => j.status !== "done");
    if (!selectedJob()) state.selected = state.jobs[0]?.id ?? null;
    renderQueue(); renderPreview();
  });

  $("start").addEventListener("click", startAll);
  $("cancel").addEventListener("click", async () => {
    state.cancelRequested = true;
    $("cancel").disabled = true;
    await invoke("cancel");
    setTimeout(() => ($("cancel").disabled = false), 800);
  });

  $("copyText").addEventListener("click", async () => {
    const j = selectedJob();
    if (!j) return;
    await navigator.clipboard.writeText(j.segments.map((s) => s.text.trim()).join("\n"));
    toast("Transcript copied");
  });
  $("openFolder").addEventListener("click", () => {
    const j = selectedJob();
    if (j?.outputs.length) T.opener.revealItemInDir(j.outputs[0]);
  });

  // Native drag & drop (gives real file paths)
  const dz = $("dropzone");
  T.webview.getCurrentWebview().onDragDropEvent((ev) => {
    const t = ev.payload.type;
    if (t === "enter" || t === "over") dz.classList.add("over");
    else dz.classList.remove("over");
    if (t === "drop") addPaths(ev.payload.paths);
  });
}

init().catch((e) => toast(String(e), true));
