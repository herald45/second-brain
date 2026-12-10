// Knowledge: grand themes › themes › items, and the rendered note with wiki links.
"use strict";

Object.assign(STRINGS.en, {
  railConnections: "Connections", railInTheme: "In this theme", railInArea: "In this area", railThemes: "Themes", railTasks: "Open tasks",
});
Object.assign(STRINGS.fr, {
  railConnections: "Connexions", railInTheme: "Dans ce thème", railInArea: "Dans ce domaine", railThemes: "Thèmes", railTasks: "Tâches ouvertes",
});

// Generated sections that describe where a note sits, not what it says: shown apart.
const RAIL = { "Connections": "railConnections", "In this theme": "railInTheme", "In this area": "railInArea", "Themes": "railThemes", "Open tasks & deadlines": "railTasks" };

// Split a note into what it says (title, body) and its context (kind, theme, side sections).
function splitNote(content) {
  const fm = content.match(/^---\n([\s\S]*?)\n---\n?/);
  const kind = fm?.[1].match(/^type:\s*(\S+)/m)?.[1] || "";
  let title = "", crumb = "", section = null;
  const body = [], rail = [];
  for (const line of content.slice(fm ? fm[0].length : 0).split("\n")) {
    let m;
    if (!title && (m = line.match(/^# (.*)$/))) { title = m[1]; continue; }
    if ((m = line.match(/^\*\*Theme:\*\*\s*(.*)$/))) { crumb = m[1]; continue; }
    if ((m = line.match(/^## (.*)$/))) {
      section = RAIL[m[1]] ? { key: RAIL[m[1]], lines: [] } : null;
      if (section) { rail.push(section); continue; }
    }
    (section ? section.lines : body).push(line);
  }
  return { kind, title, crumb, body: body.join("\n"), rail };
}

// A side list: "- [[Name]] - why" becomes the link with its reason underneath; one row per name.
function railHtml(sec) {
  const seen = new Map();
  const rest = [], tasks = [];
  for (const line of sec.lines) {
    const m = line.match(/^- \[\[([^\]|]+)\]\](?: - (.*))?$/);
    const task = line.match(/^- \S+ (.*?)(?: - due (\d{4}-\d{2}-\d{2}))? `#t\d+`$/);
    if (m) { if (!seen.get(m[1])) seen.set(m[1], m[2] || ""); }
    else if (task) tasks.push(`<li><span class="t">${esc(task[1])}</span>${task[2] ? `<span class="why">${esc(fmtDate(task[2], { day: "numeric", month: "short" }))}</span>` : ""}</li>`);
    else if (line.trim()) rest.push(line);
  }
  const links = [...seen].map(([name, why]) => `<li><span class="wl" data-wl="${esc(name)}">${esc(name)}</span>${why ? `<span class="why">${esc(why)}</span>` : ""}</li>`).join("") + tasks.join("");
  return `<section class="rail-sec"><h4>${esc(t(sec.key))}</h4>${links ? `<ul>${links}</ul>` : ""}${rest.length ? `<div class="md">${md(rest.join("\n"))}</div>` : ""}</section>`;
}

function noteHtml(content) {
  const n = splitNote(content);
  const head = n.title ? `<header class="note-head">
      ${n.kind ? `<div class="note-kind"><span class="k-dot" style="background:${kindColor(n.kind)}"></span>${esc(n.kind)}</div>` : ""}
      <h1>${inline(esc(n.title))}</h1>
      ${n.crumb ? `<div class="note-crumb">${inline(esc(n.crumb))}</div>` : ""}
    </header>` : "";
  return `${head}<div class="note-grid ${n.rail.length ? "" : "solo"}">
    <div class="md note-body">${md(n.body)}</div>
    ${n.rail.length ? `<aside class="note-rail">${n.rail.map(railHtml).join("")}</aside>` : ""}
  </div>`;
}

// "… - [[2026-12-06]]" at the end of a line is where it was written: a small date tag.
function tagSources(root) {
  for (const wl of root.querySelectorAll(".note-body li > .wl, .note-body p > .wl")) {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(wl.dataset.wl) || wl.nextSibling?.textContent?.trim()) continue;
    const before = wl.previousSibling;
    if (before?.nodeType === 3) before.textContent = before.textContent.replace(/\s+-\s*$/, "");
    wl.classList.add("src");
    wl.textContent = fmtDate(wl.dataset.wl, { day: "numeric", month: "short" });
    wl.title = wl.dataset.wl;
  }
}

views.knowledge = async (params) => {
  main().innerHTML = skeleton();
  const [{ themes }, { notes }] = await Promise.all([api.get("themes"), api.get("notes")]);
  const children = new Map();
  for (const e of themes) {
    const k = e.parent_id ?? "root";
    if (!children.has(k)) children.set(k, []);
    children.get(k).push(e);
  }
  const total = (e) => e.count + (children.get(e.id) || []).reduce((s, c) => s + total(c), 0);
  const areas = themes.filter((e) => e.kind === "area").sort((a, b) => total(b) - total(a));
  const placed = new Set();
  const nodeHtml = (e, depth) => {
    placed.add(e.id);
    const kids = (children.get(e.id) || []).sort((a, b) => (a.kind === "theme" ? 0 : 1) - (b.kind === "theme" ? 0 : 1) || a.name.localeCompare(b.name));
    return `<li class="${e.kind}"><div class="node" data-path="${esc(e.path)}"><span class="k-dot" style="background:${kindColor(e.kind)}"></span><span>${esc(e.name)}</span>${depth < 2 ? `<span class="n">${total(e) || ""}</span>` : ""}</div>${kids.length ? `<ul>${kids.map((c) => nodeHtml(c, depth + 1)).join("")}</ul>` : ""}</li>`;
  };
  const treeHtml = areas.map((a) => nodeHtml(a, 0)).join("");
  const loose = themes.filter((e) => !placed.has(e.id) && e.parent_id == null && !["area"].includes(e.kind));
  const journals = notes.filter((n) => n.path.startsWith("journal/")).reverse();
  const summaries = notes.filter((n) => n.path.startsWith("summaries/")).reverse();
  main().innerHTML = `
  <div class="page-head"><div><h1>${esc(t("knowledge"))}</h1><div class="sub">${areas.length} ${esc(t("grandThemes"))} · ${themes.length} ${esc(t("items").toLowerCase())}</div></div>
    <input class="input" id="k-filter" placeholder="${esc(t("filter"))}" style="width:260px"></div>
  <div class="split">
    <section class="sec tree-col">
      <ul class="tree" id="k-tree">${treeHtml}
        ${loose.length ? `<li class="area"><div class="node"><span class="k-dot" style="background:var(--muted)"></span>—</div><ul>${loose.map((e) => nodeHtml(e, 1)).join("")}</ul></li>` : ""}
        <li class="area"><div class="node"><span class="k-dot" style="background:${kindColor("journal")}"></span>${esc(t("journal"))}<span class="n">${journals.length}</span></div><ul>${journals.slice(0, 30).map((n) => `<li><div class="node" data-path="${esc(n.path)}">${esc(n.title)}</div></li>`).join("")}</ul></li>
        ${summaries.length ? `<li class="area"><div class="node"><span class="k-dot" style="background:var(--ok)"></span>${esc(t("synthesis"))}<span class="n">${summaries.length}</span></div><ul>${summaries.slice(0, 20).map((n) => `<li><div class="node" data-path="${esc(n.path)}">${esc(n.title)}</div></li>`).join("")}</ul></li>` : ""}
      </ul>
    </section>
    <article class="sec note-col" id="k-note"><div class="empty">${esc(t("pickNote"))}</div></article>
  </div>`;
  const byName = new Map(notes.map((n) => [n.title.toLowerCase(), n.path]));
  const show = async (path) => {
    $$("#k-tree .node").forEach((n) => n.classList.toggle("sel", n.dataset.path === path));
    try {
      const note = await api.get("note", { path });
      $("#k-note").innerHTML = noteHtml(note.content);
      tagSources($("#k-note"));
    } catch (err) { $("#k-note").innerHTML = `<div class="empty">${esc(err.message)}</div>`; }
  };
  $("#k-tree").addEventListener("click", (e) => {
    const n = e.target.closest(".node[data-path]"); if (!n) return;
    history.replaceState(null, "", `#/knowledge?note=${encodeURIComponent(n.dataset.path)}`);
    show(n.dataset.path);
  });
  $("#k-note").addEventListener("click", (e) => {
    const wl = e.target.closest(".wl"); if (!wl) return;
    const path = byName.get(wl.dataset.wl.toLowerCase()) || (/^\d{4}-\d{2}-\d{2}$/.test(wl.dataset.wl) ? `journal/${wl.dataset.wl}.md` : null);
    if (path) { history.replaceState(null, "", `#/knowledge?note=${encodeURIComponent(path)}`); show(path); }
  });
  $("#k-filter").addEventListener("input", (e) => {
    const q = e.target.value.toLowerCase();
    $$("#k-tree li").forEach((li) => { li.hidden = q && !li.textContent.toLowerCase().includes(q); });
  });
  const first = params.get("note") || areas[0]?.path;
  if (first) show(first);
};

