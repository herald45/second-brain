// Collections: the item types declared in config.toml ([[types]]) as sortable tables.
"use strict";

Object.assign(STRINGS.en, {
  collections: "Collections", noTypes: "No item types declared yet.", mentions: "Mentions", updated: "Updated",
  typesHint: "Declare what you track in config.toml, for example:", noItems: "Nothing yet. Mention one in your journal.",
});
Object.assign(STRINGS.fr, {
  collections: "Collections", noTypes: "Aucun type d'élément déclaré.", mentions: "Mentions", updated: "Mis à jour",
  typesHint: "Déclarez ce que vous suivez dans config.toml, par exemple :", noItems: "Rien pour l'instant. Mentionnez-en un dans votre journal.",
});

const TYPES_EXAMPLE = `[[types]]
name = "book"
describe = "A book read or to read."
prefix = "Book:"          # Book: Dune | author: Frank Herbert | rating: 5
fields = [
  { name = "author" },
  { name = "rating", type = "number", min = 1, max = 5 },
  { name = "status", type = "choice", choices = ["to read", "reading", "read"] },
]`;

views.collections = async (params) => {
  main().innerHTML = skeleton();
  const { types } = await api.get("types");
  if (!types.length) {
    main().innerHTML = `
    <div class="page-head"><div><h1>${esc(t("collections"))}</h1><div class="sub">${esc(t("noTypes"))}</div></div></div>
    <section class="card"><p>${esc(t("typesHint"))}</p><pre class="types-example">${esc(TYPES_EXAMPLE)}</pre></section>`;
    return;
  }
  const current = types.find((x) => x.name === params.get("type")) || types[0];
  const { items } = await api.get("items", { type: current.name, limit: 500 });
  let sort = { key: null, dir: 1 }, filter = "";
  const cell = (v) => (Array.isArray(v) ? v.join(", ") : typeof v === "boolean" ? (v ? "✓" : "—") : v ?? "");
  const value = (item, key) => (key === "title" ? item.title : item.fields[key]);
  const render = () => {
    const rows = items
      .filter((i) => !filter || JSON.stringify([i.title, i.fields]).toLowerCase().includes(filter))
      .sort((a, b) => {
        if (!sort.key) return 0;
        const va = value(a, sort.key), vb = value(b, sort.key);
        const cmp = typeof va === "number" && typeof vb === "number" ? va - vb : String(cell(va)).localeCompare(String(cell(vb)));
        return cmp * sort.dir;
      });
    const head = [["title", t("title"), "text"], ...current.fields.map((f) => [f.name, f.name.split("_").join(" "), f.type])];
    const th = ([k, label, type]) =>
      `<th data-sort="${esc(k)}" class="${sort.key === k ? "sorted" : ""} ${type === "number" ? "num" : ""}">${esc(label)}${sort.key === k ? (sort.dir > 0 ? " ↑" : " ↓") : ""}</th>`;
    const td = (i, f) => {
      const v = i.fields[f.name];
      if (f.type === "url" && v) return `<td><a href="${esc(v)}" target="_blank" rel="noopener noreferrer">↗</a></td>`;
      return `<td class="${typeof v === "number" ? "num" : ""}">${esc(cell(v))}</td>`;
    };
    $("#coll-table").innerHTML = rows.length
      ? `<table class="coll"><thead><tr>${head.map(th).join("")}<th class="num">${esc(t("mentions"))}</th><th>${esc(t("updated"))}</th></tr></thead>
        <tbody>${rows.map((i) => `<tr data-path="${esc(i.path)}"><td class="t">${esc(i.title)}</td>${current.fields.map((f) => td(i, f)).join("")}
          <td class="num">${i.mentions}</td><td class="meta">${esc((i.updated_at || "").slice(0, 10))}</td></tr>`).join("")}</tbody></table>`
      : `<div class="empty">${esc(t("noItems"))}</div>`;
  };
  main().innerHTML = `
  <div class="page-head"><div><h1>${esc(t("collections"))}</h1><div class="sub">${esc(current.describe || current.plural)}${current.prefix ? ` · <code>${esc(current.prefix)} …</code>` : ""}</div></div>
    <input class="input" id="coll-filter" placeholder="${esc(t("filter"))}" style="width:240px"></div>
  <div class="seg coll-tabs">${types.map((x) => `<button class="${x.name === current.name ? "on" : ""}" data-type="${esc(x.name)}">${esc(x.plural)} <span class="count">${x.count}</span></button>`).join("")}</div>
  <section class="card" id="coll-table" style="margin-top:14px;overflow:auto"></section>`;
  render();
  $$(".coll-tabs button").forEach((b) => (b.onclick = () => (location.hash = `#/collections?type=${encodeURIComponent(b.dataset.type)}`)));
  $("#coll-filter").oninput = (e) => { filter = e.target.value.toLowerCase(); render(); };
  $("#coll-table").addEventListener("click", async (e) => {
    const header = e.target.closest("th[data-sort]");
    if (header) { sort = { key: header.dataset.sort, dir: sort.key === header.dataset.sort ? -sort.dir : 1 }; render(); return; }
    const tr = e.target.closest("tr[data-path]");
    if (!tr || e.target.closest("a")) return;
    try {
      const note = await api.get("note", { path: tr.dataset.path });
      $("#drawer-body").innerHTML = `<div class="md">${md(note.content)}</div>`;
      $("#drawer").hidden = false;
    } catch (err) { toast(err.message, "err"); }
  });
};
