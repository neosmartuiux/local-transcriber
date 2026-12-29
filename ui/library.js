// Local Transcriber — Markdown Library view.
// Uses globals from main.js: T, invoke, $, esc, toast, fmtTime, selectedJob, state.

const Lib = (() => {
  const ICON = {
    chev: '<svg class="chev" viewBox="0 0 24 24" width="14" height="14"><path fill="currentColor" d="M9 6l6 6-6 6"/></svg>',
    dir: '<svg class="ico" viewBox="0 0 24 24" width="16" height="16"><path fill="currentColor" d="M10 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8l-2-2Z"/></svg>',
    file: '<svg class="ico" viewBox="0 0 24 24" width="16" height="16"><path fill="currentColor" d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8l-6-6Zm-1 7V3.5L18.5 9H13ZM8 13h8v2H8v-2Zm0 4h5v2H8v-2Z"/></svg>',
  };

  const L = {
    root: "",
    tree: null,
    selected: { kind: "dir", path: "" }, // what's shown in the main pane
    expanded: new Set(loadExpanded()),
    note: null, // current NoteView
    editing: false,
    query: "",
  };

  function loadExpanded() {
    try { return JSON.parse(localStorage.getItem("lt-lib-expanded") || "[]"); } catch { return []; }
  }
  function saveExpanded() {
    try { localStorage.setItem("lt-lib-expanded", JSON.stringify([...L.expanded])); } catch {}
  }

  // ---------- modal ----------
  function ask({ title, text = "", value = null, options = null, ok = "OK", danger = false }) {
    return new Promise((resolve) => {
      const m = $("modal"), input = $("modalInput"), select = $("modalSelect");
      $("modalTitle").textContent = title;
      $("modalText").textContent = text;
      input.classList.toggle("hidden", value === null);
      select.classList.toggle("hidden", !options);
      if (value !== null) input.value = value;
      if (options) select.innerHTML = options.map(([v, l]) => `<option value="${esc(v)}">${esc(l)}</option>`).join("");
      $("modalOk").textContent = ok;
      $("modalOk").classList.toggle("danger", danger);
      m.classList.remove("hidden");
      setTimeout(() => {
        if (value !== null) { input.focus(); const dot = input.value.lastIndexOf("."); input.setSelectionRange(0, dot > 0 ? dot : input.value.length); }
        else if (options) select.focus();
        else $("modalOk").focus();
      }, 0);
      const done = (v) => {
        m.classList.add("hidden");
        $("modalForm").onsubmit = null; $("modalCancel").onclick = null; m.onkeydown = null;
        resolve(v);
      };
      $("modalForm").onsubmit = (e) => { e.preventDefault(); done(value !== null ? input.value : options ? select.value : true); };
      $("modalCancel").onclick = () => done(null);
      m.onkeydown = (e) => { if (e.key === "Escape") { e.stopPropagation(); done(null); } };
    });
  }

  // ---------- helpers ----------
  const fmtDate = (s) => new Date(s * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  const crumbs = (path) => ["Library", ...path.split("/").filter(Boolean)].join("  ›  ");
  const parentOf = (path) => path.split("/").slice(0, -1).join("/");

  function allFolders(node = L.tree, out = []) {
    if (!node) return out;
    if (node.kind === "dir") {
      out.push(node.path);
      node.children?.forEach((c) => allFolders(c, out));
    }
    return out;
  }
  function findNode(path, node = L.tree) {
    if (!node) return null;
    if (node.path === path) return node;
    for (const c of node.children || []) { const f = findNode(path, c); if (f) return f; }
    return null;
  }
  function countNotes(node) {
    return (node.children || []).reduce((n, c) => n + (c.kind === "file" ? 1 : countNotes(c)), 0);
  }
  function folderOptions(exclude = null) {
    return allFolders()
      .filter((f) => exclude === null || (f !== exclude && !f.startsWith(exclude + "/")))
      .map((f) => [f, f ? "Library / " + f.split("/").join(" / ") : "Library (top level)"]);
  }

  // ---------- data ----------
  async function refresh() {
    try {
      L.tree = await invoke("library_tree");
    } catch (e) { toast(String(e), true); return; }
    // keep selection valid
    if (!findNode(L.selected.path)) L.selected = { kind: "dir", path: "" };
    fillFolderSelect();
    if (L.query) runSearch(L.query); else renderTree();
    if (L.selected.kind === "dir") showFolder(L.selected.path);
  }

  function fillFolderSelect() {
    const sel = $("libraryFolder");
    const cur = sel.value || state.savedLibraryFolder || "";
    sel.innerHTML = folderOptions().map(([v, l]) => `<option value="${esc(v)}">${esc(l)}</option>`).join("");
    sel.value = allFolders().includes(cur) ? cur : "";
  }

  // ---------- tree ----------
  function renderTree() {
    const box = $("libTree");
    if (!L.tree) return;
    const rootSel = L.selected.kind === "dir" && L.selected.path === "";
    const kids = L.tree.children || [];
    box.innerHTML =
      `<ul><li class="open"><div class="item ${rootSel ? "selected" : ""}" data-kind="dir" data-path="" role="treeitem">` +
      `${ICON.dir}<span class="label">Library</span><span class="count">${countNotes(L.tree)}</span></div>` +
      (kids.length ? `<ul>${kids.map(nodeHtml).join("")}</ul>` : `<div class="empty-note">No notes yet.</div>`) +
      `</li></ul>`;
  }
  function nodeHtml(n) {
    const sel = L.selected.path === n.path && L.selected.kind === n.kind ? "selected" : "";
    if (n.kind === "dir") {
      const open = L.expanded.has(n.path) ? "open" : "";
      return `<li class="${open}"><div class="item ${sel}" data-kind="dir" data-path="${esc(n.path)}" role="treeitem" title="${esc(n.path)}">` +
        `${ICON.chev}${ICON.dir}<span class="label">${esc(n.name)}</span><span class="count">${countNotes(n)}</span></div>` +
        `<ul>${(n.children || []).map(nodeHtml).join("")}</ul></li>`;
    }
    const label = n.title || n.name.replace(/\.md$/i, "");
    return `<li><div class="item ${sel}" data-kind="file" data-path="${esc(n.path)}" role="treeitem" title="${esc(n.path)}">` +
      `<span class="chev"></span>${ICON.file}<span class="label">${esc(label)}</span></div></li>`;
  }

  // ---------- search ----------
  let searchTimer;
  function onSearchInput() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => runSearch($("libSearch").value), 180);
  }
  async function runSearch(q) {
    L.query = q.trim();
    if (!L.query) { renderTree(); return; }
    let hits = [];
    try { hits = await invoke("library_search", { query: L.query }); } catch (e) { toast(String(e), true); }
    const re = new RegExp(L.query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
    const hl = (s) => esc(s).replace(re, (m) => `<mark>${m}</mark>`);
    $("libTree").innerHTML = hits.length
      ? `<ul class="hits">${hits.map((h) => `<li data-kind="file" data-path="${esc(h.path)}" class="${L.selected.path === h.path ? "selected" : ""}">
          <div class="t">${hl(h.title)}</div><div class="p">${esc(h.path)}</div><div class="s">${hl(h.snippet)}</div></li>`).join("")}</ul>`
      : `<div class="empty-note">No matches for “${esc(L.query)}”.</div>`;
  }

  // ---------- main pane ----------
  function showPane(which) {
    $("libEmpty").classList.toggle("hidden", which !== "empty");
    $("folderView").classList.toggle("hidden", which !== "folder");
    $("noteView").classList.toggle("hidden", which !== "note");
  }

  function showFolder(path) {
    L.selected = { kind: "dir", path };
    L.note = null;
    const node = findNode(path);
    if (!node) return;
    if (path === "" && !(node.children || []).length) { showPane("empty"); return; }
    showPane("folder");
    $("folderCrumbs").textContent = crumbs(parentOf(path));
    $("folderTitle").textContent = path ? node.name : "Library";
    for (const id of ["folderRename", "folderMove", "folderDelete"]) $(id).classList.toggle("hidden", path === "");
    const kids = node.children || [];
    $("folderCards").innerHTML = kids.length
      ? kids.map((c) => `<div class="card ${c.kind}" data-kind="${c.kind}" data-path="${esc(c.path)}">
          <div class="t">${esc(c.kind === "dir" ? c.name : c.title || c.name.replace(/\.md$/i, ""))}</div>
          <div class="d">${c.kind === "dir" ? `${countNotes(c)} notes` : fmtDate(c.modified)}</div></div>`).join("")
      : `<p class="muted">This folder is empty. Use “Move” on a note to put it here.</p>`;
  }

  async function openNote(path) {
    if (L.editing && !(await confirmDiscard())) return;
    let v;
    try { v = await invoke("library_read", { path }); } catch (e) { toast(String(e), true); return; }
    L.note = v;
    L.selected = { kind: "file", path: v.path };
    // reveal in tree
    const parts = v.path.split("/");
    for (let i = 1; i < parts.length; i++) L.expanded.add(parts.slice(0, i).join("/"));
    saveExpanded();
    if (!L.query) renderTree();
    else document.querySelectorAll("#libTree .hits li").forEach((li) => li.classList.toggle("selected", li.dataset.path === v.path));
    renderNote();
  }

  function renderNote() {
    const v = L.note;
    showPane("note");
    setEditing(false);
    $("noteCrumbs").textContent = crumbs(parentOf(v.path));
    $("noteTitle").textContent = v.title;
    const m = v.meta || {};
    const chips = [];
    if (m.language) chips.push(`<span class="chip">Language <b>${esc(m.language)}</b></span>`);
    if (m.duration) chips.push(`<span class="chip">Duration <b>${esc(m.duration)}</b></span>`);
    if (m.model) chips.push(`<span class="chip">Model <b>${esc(m.model)}</b></span>`);
    chips.push(`<span class="chip">Edited <b>${fmtDate(v.modified)}</b></span>`);
    if (m.source) chips.push(`<span class="chip link" id="chipSource" title="${esc(m.source)}">▶ Open source media</span>`);
    $("noteChips").innerHTML = chips.join("");
    const body = $("noteBody");
    body.innerHTML = v.html;
    // style "**[00:05]**" timestamps
    body.querySelectorAll("strong").forEach((s) => { if (/^\[\d{1,2}:\d{2}(:\d{2})?\]$/.test(s.textContent.trim())) s.classList.add("ts"); });
    // external links open in the browser, not inside the app
    body.querySelectorAll("a[href]").forEach((a) => a.addEventListener("click", (e) => {
      e.preventDefault();
      if (/^https?:/i.test(a.href)) T.opener.openUrl(a.href);
    }));
    body.scrollTop = 0;
  }

  // ---------- editing ----------
  function setEditing(on) {
    L.editing = on;
    $("noteBody").classList.toggle("hidden", on);
    $("noteEditorWrap").classList.toggle("hidden", !on);
    $("noteEdit").textContent = on ? "Preview" : "Edit";
    if (on) { $("noteEditor").value = L.note.raw; $("noteEditor").focus(); }
  }
  async function confirmDiscard() {
    if ($("noteEditor").value === L.note?.raw) { setEditing(false); return true; }
    const ok = await ask({ title: "Discard changes?", text: "Your edits to this note haven't been saved.", ok: "Discard", danger: true });
    if (ok) setEditing(false);
    return !!ok;
  }
  async function saveNote() {
    try {
      L.note = await invoke("library_write", { path: L.note.path, content: $("noteEditor").value });
      toast("Saved");
      await refresh();
      renderNote();
    } catch (e) { toast(String(e), true); }
  }

  // ---------- actions ----------
  async function newFolder() {
    const parent = L.selected.kind === "dir" ? L.selected.path : parentOf(L.selected.path);
    const name = await ask({ title: "New folder", text: `Inside: ${crumbs(parent)}`, value: "", ok: "Create" });
    if (!name) return;
    try {
      const p = await invoke("library_mkdir", { parent, name });
      if (parent) L.expanded.add(parent);
      saveExpanded();
      await refresh();
      showFolder(p); renderTree();
    } catch (e) { toast(String(e), true); }
  }
  async function renameItem(path, isDir) {
    const current = path.split("/").pop().replace(/\.md$/i, "");
    const name = await ask({ title: isDir ? "Rename folder" : "Rename note", value: current, ok: "Rename" });
    if (!name || name === current) return;
    try {
      const p = await invoke("library_rename", { path, newName: name });
      await refresh();
      if (isDir) { showFolder(p); renderTree(); } else openNote(p);
    } catch (e) { toast(String(e), true); }
  }
  async function moveItem(path, isDir) {
    const opts = folderOptions(isDir ? path : null).filter(([f]) => f !== parentOf(path));
    if (!opts.length) { toast("Create another folder first (+ Folder)."); return; }
    const dest = await ask({ title: `Move “${path.split("/").pop()}”`, text: "Move to:", options: opts, ok: "Move" });
    if (dest === null) return;
    try {
      const p = await invoke("library_move", { path, dest });
      if (dest) L.expanded.add(dest);
      saveExpanded();
      await refresh();
      if (isDir) { showFolder(p); renderTree(); } else openNote(p);
      toast(`Moved to ${dest || "Library"}`);
    } catch (e) { toast(String(e), true); }
  }
  async function deleteItem(path, isDir) {
    const node = findNode(path);
    const extra = isDir && node ? ` and the ${countNotes(node)} note(s) inside it` : "";
    const ok = await ask({ title: isDir ? "Delete folder?" : "Delete note?", text: `“${path.split("/").pop()}”${extra} will be moved to the Recycle Bin.`, ok: "Delete", danger: true });
    if (!ok) return;
    try {
      await invoke("library_delete", { path });
      L.selected = { kind: "dir", path: parentOf(path) };
      await refresh();
      showFolder(L.selected.path); renderTree();
      toast("Moved to Recycle Bin");
    } catch (e) { toast(String(e), true); }
  }
  async function changeRoot() {
    const dir = await T.dialog.open({ directory: true, title: "Choose library folder" });
    if (!dir) return;
    try {
      L.root = await invoke("library_set_root", { path: dir });
      $("libRoot").textContent = L.root;
      L.selected = { kind: "dir", path: "" };
      L.expanded.clear(); saveExpanded();
      await refresh();
      toast("Library folder changed");
    } catch (e) { toast(String(e), true); }
  }

  // ---------- view switching ----------
  function show() { switchView("library"); }
  function switchView(view) {
    document.querySelectorAll(".tab").forEach((t) => t.classList.toggle("active", t.dataset.view === view));
    document.querySelectorAll(".view").forEach((v) => v.classList.toggle("hidden", v.id !== "view-" + view));
    try { localStorage.setItem("lt-view", view); } catch {}
    if (view === "library") refresh();
    if (view === "dictate" && window.Dictate) Dictate.show();
  }

  // ---------- wiring ----------
  async function init() {
    try {
      const info = await invoke("library_info");
      L.root = info.root;
      $("libRoot").textContent = info.root;
    } catch (e) { toast(String(e), true); }
    await refresh();

    document.querySelectorAll(".tab").forEach((t) => t.addEventListener("click", () => switchView(t.dataset.view)));
    $("libSearch").addEventListener("input", onSearchInput);
    $("libSearch").addEventListener("keydown", (e) => { if (e.key === "Escape") { $("libSearch").value = ""; runSearch(""); } });
    $("libRefresh").addEventListener("click", refresh);
    $("libNewFolder").addEventListener("click", newFolder);
    $("libOpenRoot").addEventListener("click", () => T.opener.openPath(L.root));
    $("libChangeRoot").addEventListener("click", changeRoot);

    $("libTree").addEventListener("click", async (e) => {
      const it = e.target.closest("[data-path]");
      if (!it) return;
      const path = it.dataset.path;
      if (it.dataset.kind === "dir") {
        if (L.editing && !(await confirmDiscard())) return;
        const onChevron = e.target.closest(".chev");
        if (path !== "" && (onChevron || L.selected.path === path)) {
          L.expanded.has(path) ? L.expanded.delete(path) : L.expanded.add(path);
        } else if (path !== "") L.expanded.add(path);
        saveExpanded();
        showFolder(path);
        renderTree();
      } else openNote(path);
    });
    $("folderCards").addEventListener("click", (e) => {
      const c = e.target.closest("[data-path]");
      if (!c) return;
      if (c.dataset.kind === "dir") { L.expanded.add(c.dataset.path); saveExpanded(); showFolder(c.dataset.path); renderTree(); }
      else openNote(c.dataset.path);
    });

    $("folderRename").addEventListener("click", () => renameItem(L.selected.path, true));
    $("folderMove").addEventListener("click", () => moveItem(L.selected.path, true));
    $("folderDelete").addEventListener("click", () => deleteItem(L.selected.path, true));

    $("noteEdit").addEventListener("click", () => (L.editing ? confirmDiscard() : setEditing(true)));
    $("noteSave").addEventListener("click", saveNote);
    $("noteCancel").addEventListener("click", confirmDiscard);
    $("noteRename").addEventListener("click", () => renameItem(L.note.path, false));
    $("noteMove").addEventListener("click", () => moveItem(L.note.path, false));
    $("noteDelete").addEventListener("click", () => deleteItem(L.note.path, false));
    $("noteReveal").addEventListener("click", () => T.opener.revealItemInDir(L.note.abs_path));
    $("noteCopy").addEventListener("click", async () => {
      await navigator.clipboard.writeText(L.editing ? $("noteEditor").value : L.note.raw);
      toast("Markdown copied");
    });
    $("noteChips").addEventListener("click", (e) => {
      if (e.target.closest("#chipSource")) {
        const src = L.note?.meta?.source;
        if (src) T.opener.openPath(src.replace(/\//g, "\\")).catch(() => toast("Source media not found", true));
      }
    });

    $("openInLibrary").addEventListener("click", () => {
      const j = selectedJob();
      if (j?.libraryPath) { show(); openNote(j.libraryPath); }
    });

    document.addEventListener("keydown", (e) => {
      const libVisible = !$("view-library").classList.contains("hidden");
      if (!libVisible || !$("modal").classList.contains("hidden")) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && L.editing) { e.preventDefault(); saveNote(); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") { e.preventDefault(); $("libSearch").focus(); $("libSearch").select(); }
      else if (e.key === "Escape" && L.editing) { e.preventDefault(); confirmDiscard(); }
    });

    let lastView = "transcribe";
    try { lastView = localStorage.getItem("lt-view") || "transcribe"; } catch {}
    if (lastView === "library") switchView("library");
  }

  return { init, refresh, show, switchView, openNote, ask };
})();
window.Lib = Lib;
Lib.init().catch((e) => toast(String(e), true));
