// Command menu (Ctrl K, /) and global shortcuts.
// One list: commands that match what you type, then matching notes, then
// "Ask your notes". `c` opens it as a quick task entry, `?` lists the shortcuts.
"use strict";

Object.assign(STRINGS.en, {
  cmdPlaceholder: "Type a command or search…", groupNav: "Go to", groupActions: "Actions", groupNotes: "Notes", groupAsk: "Ask",
  newTask: "New task", askAbout: "Ask your notes: “{q}”", askNotes: "Ask your notes", toggleTheme: "Switch light / dark", switchLang: "Passer en français",
  undoLast: "Undo last change", shortcuts: "Keyboard shortcuts", writeToday: "Write today's journal",
  taskHint: "Enter adds it. A date in the text sets the deadline.", hintNav: "navigate", hintRun: "select", hintClose: "close",
  openMenu: "Open the command menu", filterShortcuts: "Filter shortcuts…", goTo: "Go to", nextView: "Switch view by position",
});
Object.assign(STRINGS.fr, {
  cmdPlaceholder: "Tapez une commande ou cherchez…", groupNav: "Aller à", groupActions: "Actions", groupNotes: "Notes", groupAsk: "Demander",
  newTask: "Nouvelle tâche", askAbout: "Interroger vos notes : « {q} »", askNotes: "Interroger vos notes", toggleTheme: "Basculer clair / sombre", switchLang: "Switch to English",
  undoLast: "Annuler la dernière modification", shortcuts: "Raccourcis clavier", writeToday: "Écrire le journal du jour",
  taskHint: "Entrée l'ajoute. Une date dans le texte fixe l'échéance.", hintNav: "naviguer", hintRun: "choisir", hintClose: "fermer",
  openMenu: "Ouvrir le menu de commandes", filterShortcuts: "Filtrer les raccourcis…", goTo: "Aller à", nextView: "Changer de vue par position",
});

// `g` then a letter, as in most keyboard-first tools.
const GO_KEYS = { h: "today", l: "calendar", j: "journal", t: "tasks", k: "knowledge", c: "collections", g: "graph", a: "activity" };
const keysFor = (view) => { const k = Object.keys(GO_KEYS).find((x) => GO_KEYS[x] === view); return k ? ["G", k.toUpperCase()] : []; };
const kbd = (keys) => keys.map((k) => `<kbd>${esc(k)}</kbd>`).join("");
const typingIn = (el) => /INPUT|TEXTAREA|SELECT/.test(el?.tagName) || el?.isContentEditable;

function commands() {
  const nav = $$("#nav a").map((a) => ({
    group: "groupNav", label: t(a.dataset.view), icon: `ico-${a.dataset.view}`, keys: keysFor(a.dataset.view),
    run: () => { location.hash = a.getAttribute("href"); },
  }));
  return [
    ...nav,
    { group: "groupActions", label: t("newTask"), icon: "ico-plus", keys: ["C"], run: () => palette.open("task") },
    { group: "groupActions", label: t("newEvent"), icon: "ico-cal", keys: ["E"], run: () => openEventForm() },
    { group: "groupActions", label: t("planWeek"), icon: "ico-tasks", keys: ["P"], run: openPlan },
    { group: "groupActions", label: t("writeToday"), icon: "ico-journal", keys: [], run: () => { location.hash = "#/journal"; } },
    { group: "groupActions", label: t("undoLast"), icon: "ico-undo", keys: ["Ctrl", "Z"], run: undoLast },
    { group: "groupActions", label: t("toggleTheme"), icon: "ico-moon", keys: [], run: () => $("#theme-toggle").click() },
    { group: "groupActions", label: t("switchLang"), icon: "ico-lang", keys: [], run: () => $("#lang-toggle").click() },
    { group: "groupActions", label: t("shortcuts"), icon: "ico-keys", keys: ["?"], run: () => palette.open("help") },
  ];
}

const palette = {
  mode: "cmd", sel: 0, items: [], hits: [], q: "", timer: null, seq: 0,
  open(mode = "cmd") {
    this.mode = mode; this.q = ""; this.hits = []; this.sel = 0;
    const input = $("#palette-input");
    input.value = "";
    input.placeholder = mode === "task" ? t("addTask") : mode === "help" ? t("filterShortcuts") : t("cmdPlaceholder");
    $("#palette .palette-top .ico").className = `ico ${mode === "task" ? "ico-plus" : mode === "help" ? "ico-keys" : "ico-search"}`;
    $("#palette").dataset.mode = mode;
    $("#palette").hidden = false;
    this.render();
    input.focus();
  },
  close() { $("#palette").hidden = true; },
  render() {
    const box = $("#palette-results");
    if (this.mode === "task") { this.items = []; box.innerHTML = `<div class="palette-note">${esc(t("taskHint"))}</div>`; return; }
    if (this.mode === "help") { this.items = []; box.innerHTML = helpHtml(); return; }
    const q = this.q.trim().toLowerCase();
    const cmds = commands().filter((c) => !q || c.label.toLowerCase().includes(q) || t(c.group).toLowerCase().includes(q));
    const notes = this.hits.map((h) => ({ group: "groupNotes", label: h.title, sub: h.snippet, kind: h.kind, run: () => this.go(h) }));
    const ask = q ? [{ group: "groupAsk", label: t("askAbout", { q: this.q.trim() }), icon: "ico-spark", keys: ["↵"], run: () => this.ask(this.q.trim()) }] : [];
    this.items = [...cmds, ...notes, ...ask];
    this.sel = Math.min(Math.max(this.sel, 0), Math.max(this.items.length - 1, 0));
    let group = "";
    box.innerHTML = this.items.map((it, i) => {
      const head = it.group !== group ? `<div class="group">${esc(t((group = it.group)))}</div>` : "";
      const lead = it.icon ? `<i class="ico ${it.icon}"></i>` : `<span class="k-dot" style="background:${kindColor(it.kind)}"></span>`;
      return `${head}<div class="hit ${i === this.sel ? "sel" : ""}" data-i="${i}">${lead}<span class="t">${esc(it.label)}</span>${it.sub ? `<span class="s">${esc(it.sub)}</span>` : ""}<span class="keys">${kbd(it.keys || [])}</span></div>`;
    }).join("");
    box.querySelector(".hit.sel")?.scrollIntoView({ block: "nearest" });
  },
  async search(q) {
    this.q = q; this.sel = 0;
    const seq = ++this.seq;
    this.render();
    if (q.trim().length < 2) { this.hits = []; return; }
    try { const r = await api.get("search", { q, limit: 8 }); if (seq === this.seq) this.hits = r.hits; } catch { this.hits = []; }
    if (seq === this.seq) this.render();
  },
  go(hit) {
    this.close();
    const path = (hit.source || "").split(":")[0];
    if (hit.kind === "task") location.hash = "#/tasks";
    else if (path) location.hash = `#/knowledge?note=${encodeURIComponent(path)}`;
  },
  async ask(q) {
    const box = $("#palette-results");
    this.items = [];
    box.innerHTML = `<div class="answer"><span class="spin"></span> ${esc(t("asking"))}</div>`;
    try {
      const r = await api.job("ask", { question: q });
      box.innerHTML = `<div class="answer md">${md(r.text)}</div>${(r.sources || []).map((s) => `<div class="palette-note">${esc(typeof s === "string" ? s : JSON.stringify(s))}</div>`).join("")}`;
    } catch (err) { box.innerHTML = `<div class="answer" style="color:var(--due)">${esc(err.message)}</div>`; }
  },
  async addTask(text) {
    const input = $("#palette-input");
    input.disabled = true;
    try { await api.job("task_add", { text }); toast(t("taskAdded"), "ok", { label: t("undo"), run: () => undoLast("task_created") }); this.close(); dispatchEvent(new Event("sb:changed")); }
    catch (err) { toast(err.message, "err"); }
    input.disabled = false;
  },
  bind() {
    const input = $("#palette-input");
    input.addEventListener("input", () => {
      if (this.mode === "task") return;
      if (this.mode === "help") { this.q = input.value; this.render(); return; }
      this.q = input.value; this.sel = 0; this.render();
      clearTimeout(this.timer); this.timer = setTimeout(() => this.search(input.value), 140);
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "Escape") { e.preventDefault(); this.close(); }
      else if (e.key === "ArrowDown" || (e.ctrlKey && e.key === "n")) { e.preventDefault(); this.sel = Math.min(this.items.length - 1, this.sel + 1); this.render(); }
      else if (e.key === "ArrowUp" || (e.ctrlKey && e.key === "p")) { e.preventDefault(); this.sel = Math.max(0, this.sel - 1); this.render(); }
      else if (e.key === "Enter") {
        e.preventDefault();
        if (this.mode === "task") { if (input.value.trim()) this.addTask(input.value.trim()); return; }
        const it = this.items[this.sel];
        if (it) { if (it.group !== "groupAsk") this.close(); it.run(); }
      }
    });
    $("#palette-results").addEventListener("click", (e) => {
      const h = e.target.closest("[data-i]"); if (!h) return;
      const it = this.items[Number(h.dataset.i)];
      if (it.group !== "groupAsk") this.close();
      it.run();
    });
    $("#palette-results").addEventListener("mousemove", (e) => {
      const h = e.target.closest("[data-i]"); if (!h || Number(h.dataset.i) === this.sel) return;
      this.sel = Number(h.dataset.i);
      $$("#palette-results .hit").forEach((x) => x.classList.toggle("sel", x === h));
    });
    $("#palette").addEventListener("click", (e) => { if (e.target.id === "palette") this.close(); });
  },
};

function helpHtml() {
  const rows = [
    [["Ctrl", "K", "/"], t("openMenu")], [["C"], t("newTask")], [["E"], t("newEvent")], [["P"], t("planWeek")],
    ...Object.entries(GO_KEYS).map(([k, v]) => [["G", k.toUpperCase()], `${t("goTo")} ${t(v)}`]),
    [["1", "–", "7"], t("nextView")], [["Ctrl", "Z"], t("undoLast")], [["Ctrl", "S"], t("save")], [["?"], t("shortcuts")],
  ];
  const q = palette.q.trim().toLowerCase();
  return `<div class="group">${esc(t("shortcuts"))}</div>` + rows.filter(([, l]) => !q || l.toLowerCase().includes(q))
    .map(([k, l]) => `<div class="hit static"><span class="t">${esc(l)}</span><span class="keys">${kbd(k)}</span></div>`).join("");
}

palette.bind();

// Global shortcuts. Single keys only fire outside text fields.
let pendingG = 0;
addEventListener("keydown", (e) => {
  const mod = e.ctrlKey || e.metaKey;
  const typing = typingIn(document.activeElement);
  const open = !$("#palette").hidden;
  if (mod && e.key.toLowerCase() === "k") { e.preventDefault(); open && palette.mode === "cmd" ? palette.close() : palette.open(); return; }
  if (open || typing || e.altKey || !$("#drawer").hidden) return;
  if (mod && e.key.toLowerCase() === "z" && !e.shiftKey) { e.preventDefault(); undoLast(); return; }
  if (mod) return;
  if (pendingG && Date.now() - pendingG < 1200 && GO_KEYS[e.key]) {
    e.preventDefault(); pendingG = 0; location.hash = `#/${GO_KEYS[e.key]}`; return;
  }
  pendingG = 0;
  if (e.key === "g") pendingG = Date.now();
  else if (e.key === "/") { e.preventDefault(); palette.open(); }
  else if (e.key === "c") { e.preventDefault(); palette.open("task"); }
  else if (e.key === "e") { e.preventDefault(); openEventForm(); }
  else if (e.key === "p") { e.preventDefault(); openPlan(); }
  else if (e.key === "?") { e.preventDefault(); palette.open("help"); }
});
