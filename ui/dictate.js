// Local Transcriber — Dictate view.
// Uses globals from main.js and library.js: invoke, listen, $, toast, fmtTime, Lib.

const Dictate = (() => {
  const D = { running: false, stopping: false, startedAt: 0, timer: null, info: null, capturing: false, lang: "" };

  // ---------- text ----------
  function append(text) {
    const t = $("dictText");
    const atEnd = t.selectionStart === t.value.length;
    const [from, to, top] = [t.selectionStart, t.selectionEnd, t.scrollTop];
    const gap = t.value && !/\s$/.test(t.value) && /\s$/.test(text) ? " " : "";
    t.value += gap + text;
    if (atEnd || document.activeElement !== t) { t.setSelectionRange(t.value.length, t.value.length); t.scrollTop = t.scrollHeight; }
    else { t.setSelectionRange(from, to); t.scrollTop = top; } // the user is correcting something further up
    keep();
  }
  function keep() {
    try { localStorage.setItem("lt-dictation", $("dictText").value); } catch {}
    buttons();
  }
  function buttons() {
    const none = !$("dictText").value.trim();
    for (const id of ["dictCopy", "dictSave", "dictClear"]) $(id).disabled = none;
  }

  // ---------- state ----------
  function status() {
    const s = $("dictStatus");
    if (D.stopping) s.textContent = "Writing the last words…";
    else if (D.running) s.textContent = `Listening · ${fmtTime((Date.now() - D.startedAt) / 1000)}${D.lang ? " · " + D.lang : ""}`;
    else s.textContent = "Ready";
    $("dictRecordLabel").textContent = D.running ? "Stop" : "Start recording";
    $("dictRecord").classList.toggle("on", D.running);
    $("dictRecord").disabled = D.stopping || (!D.running && !D.info?.ready);
    $("dictMic").disabled = D.running;
  }
  function begin() {
    D.running = true; D.stopping = false; D.lang = ""; D.startedAt = Date.now();
    clearInterval(D.timer);
    D.timer = setInterval(status, 500);
    status();
  }
  function end() {
    D.running = D.stopping = false;
    clearInterval(D.timer);
    $("dictLevel").style.width = "0";
    $("dictLive").textContent = "";
    status();
  }
  async function toggle() {
    if (D.stopping) return;
    try {
      if (D.running) { D.stopping = true; status(); await invoke("dictation_stop"); }
      else { $("dictRecord").disabled = true; await invoke("dictation_start"); }
    } catch (e) { end(); toast(String(e), true); }
  }

  const label = (keys) => keys.replace(/Key(?=[A-Z]$)|Digit(?=\d$)/, "").split("+").join(" + ");
  async function show() {
    try { D.info = await invoke("dictation_info"); } catch (e) { toast(String(e), true); return; }
    const i = D.info;
    $("dictDownloadWrap").classList.toggle("hidden", i.ready);
    $("dictDownload").textContent = `Download TinyASR (${i.size_mb} MB)`;
    $("dictLangs").textContent = i.languages.join(", ");
    $("dictMic").innerHTML = ["", ...i.microphones].map((m) => `<option value="${esc(m)}">${m ? esc(m) : "Windows default"}</option>`).join("");
    $("dictMic").value = i.microphones.includes(i.microphone) ? i.microphone : "";
    if (!D.capturing) hotkey();
    status(); buttons();
  }
  function hotkey() {
    const { hotkey: k, hotkey_error: err } = D.info;
    $("dictHotkey").textContent = k ? label(k) : "Choose keys";
    $("dictHotkeyOff").classList.toggle("hidden", !k);
    $("dictHotkeyHint").textContent = err || (k
      ? "Click where you want the text, press the keys, and speak. Press them again to stop. Works while this app is open."
      : "Set a hotkey to dictate into Word, WhatsApp, your browser and other apps.");
  }

  // ---------- choosing the hotkey ----------
  function capture(on) {
    D.capturing = on;
    if (on) { $("dictHotkey").textContent = "Press the keys…"; $("dictHotkeyHint").textContent = "Use Ctrl or Alt with another key. Esc to cancel."; }
    else hotkey();
  }
  async function onKey(e) {
    if (!D.capturing) return;
    e.preventDefault(); e.stopPropagation();
    if (e.key === "Escape") { capture(false); return; }
    if (["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(e.key)) return;
    const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
    const alone = /^F([1-9]|1\d|2[0-4])$/.test(e.code);
    if (!alone && !e.ctrlKey && !e.altKey && !e.metaKey) { $("dictHotkeyHint").textContent = "Add Ctrl or Alt, so normal typing doesn't start it."; return; }
    await setHotkey([...mods, e.code].join("+"));
  }
  async function setHotkey(keys) {
    let error = null;
    try { await invoke("dictation_set_hotkey", { keys }); } catch (e) { error = String(e); }
    D.capturing = false;
    await show();
    if (error) toast(error, true);
  }

  async function download() {
    const b = $("dictDownload");
    b.disabled = true;
    try { await invoke("download_model", { name: "tinyasr" }); toast("TinyASR downloaded"); }
    catch (e) { toast(`Download failed: ${e}`, true); }
    b.disabled = false;
    await show();
    refreshModels();
  }
  async function save() {
    const text = $("dictText").value.trim();
    const first = text.split(/\s+/).slice(0, 6).join(" ").replace(/[\\/:*?"<>|.।]+/g, "").slice(0, 60);
    const title = await Lib.ask({ title: "Save to Library", text: "Name this note", value: first || "Dictation", ok: "Save" });
    if (title === null) return;
    try { const p = await invoke("library_save_text", { folder: $("libraryFolder").value || "", title, text }); toast(`Saved to Library: ${p}`); Lib.refresh(); }
    catch (e) { toast(String(e), true); }
  }

  // ---------- wiring ----------
  function init() {
    try { $("dictText").value = localStorage.getItem("lt-dictation") || ""; } catch {}
    $("dictRecord").addEventListener("click", toggle);
    $("dictText").addEventListener("input", keep);
    $("dictMic").addEventListener("change", () => invoke("dictation_set_mic", { name: $("dictMic").value || null }).catch((e) => toast(String(e), true)));
    $("dictHotkey").addEventListener("click", () => capture(true));
    $("dictHotkey").addEventListener("blur", () => D.capturing && capture(false));
    window.addEventListener("keydown", onKey, true);
    $("dictHotkeyOff").addEventListener("click", () => setHotkey(""));
    $("dictLangsChange").addEventListener("click", () => {
      Lib.switchView("transcribe");
      $("model").value = TINY;
      $("model").dispatchEvent(new Event("change"));
      $("tinyLangs").open = true;
      $("tinyLangs").scrollIntoView({ block: "nearest" });
    });
    $("dictDownload").addEventListener("click", download);
    $("dictCopy").addEventListener("click", async () => { await navigator.clipboard.writeText($("dictText").value.trim()); toast("Copied"); });
    $("dictSave").addEventListener("click", save);
    $("dictClear").addEventListener("click", async () => {
      if ($("dictText").value.length > 200 && !(await Lib.ask({ title: "Clear your text?", text: "It isn't saved anywhere else unless you copied it or saved it to the Library.", ok: "Clear", danger: true }))) return;
      $("dictText").value = ""; keep();
    });

    listen("dictation", ({ payload: p }) => {
      switch (p.kind) {
        case "started": begin(); break;
        case "language": D.lang = p.text; status(); break;
        case "level": $("dictLevel").style.width = `${Math.min(100, Math.sqrt(p.level) * 180)}%`; break;
        case "partial": $("dictLive").textContent = p.text; break;
        case "final": append(p.text); $("dictLive").textContent = ""; break;
        case "error": toast(p.text, true); break;
        case "stopped": end(); break;
      }
    });
    listen("download-progress", ({ payload: p }) => {
      if (p.name === TINY && $("dictDownload").disabled) $("dictDownload").textContent = `Downloading… ${(p.received / 1e6).toFixed(0)} / ${(p.total / 1e6).toFixed(0)} MB`;
    });
    show();
    try { if (localStorage.getItem("lt-view") === "dictate") Lib.switchView("dictate"); } catch {}
  }

  return { init, show };
})();
window.Dictate = Dictate;
Dictate.init();
