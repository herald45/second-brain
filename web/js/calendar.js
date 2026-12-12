// Calendar: day, week and month, everything you can move moved by dragging.
// Events and work sessions are dragged to another time or day and resized from their
// bottom edge; dragging on an empty slot creates an event; a task dropped on a day gets
// that day as its deadline. The state lives in the URL (#/calendar?view=week&date=…).
"use strict";

Object.assign(STRINGS.en, {
  calendar: "Calendar", dayView: "Day view", viewDay: "Day", viewWeek: "Week", viewMonth: "Month", goToday: "Today",
  hoursFrom: "From", hoursTo: "to", prev: "Previous", next: "Next", moved: "Moved", noDeadlineTasks: "Every task has a deadline.",
  dragHint: "Drag a task onto a day to give it a deadline.", moreItems: "+{n} more", outsideHours: "{n} outside these hours",
});
Object.assign(STRINGS.fr, {
  calendar: "Calendrier", dayView: "Vue journée", viewDay: "Jour", viewWeek: "Semaine", viewMonth: "Mois", goToday: "Aujourd'hui",
  hoursFrom: "De", hoursTo: "à", prev: "Précédent", next: "Suivant", moved: "Déplacé", noDeadlineTasks: "Toutes les tâches ont une échéance.",
  dragHint: "Glisse une tâche sur un jour pour lui donner une échéance.", moreItems: "+{n} autres", outsideHours: "{n} hors de ces heures",
});

const CAL_VIEWS = ["day", "week", "month"];
const SNAP = 15;
const dayRange = () => {
  const [a, b] = (localStorage.getItem("sb.dayRange") || "6-23").split("-").map(Number);
  return a >= 0 && b <= 24 && a < b ? [a, b] : [6, 23];
};
const hourLabel = (h) => (lang === "fr" ? `${h}h` : `${String(h).padStart(2, "0")}:00`);
const isoUtc = (d) => d.toISOString().replace(/\.\d{3}Z$/, "Z");
const hm = (d) => `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
const snap = (m) => Math.round(m / SNAP) * SNAP;
const mondayOf = (d) => addDays(d, -((d.getDay() + 6) % 7));

// Side-by-side columns for events that overlap: each cluster shares its width.
function lanes(items) {
  const out = []; let cluster = [], end = 0;
  const flush = () => { const cols = Math.max(...cluster.map((x) => x.col)) + 1; cluster.forEach((x) => (x.cols = cols)); cluster = []; };
  for (const it of [...items].sort((a, b) => a.from - b.from || b.to - a.to)) {
    if (cluster.length && it.from >= end) flush();
    const used = new Set(cluster.filter((x) => x.to > it.from).map((x) => x.col));
    let col = 0; while (used.has(col)) col++;
    const x = { ...it, col }; cluster.push(x); out.push(x); end = Math.max(end, it.to);
  }
  if (cluster.length) flush();
  return out;
}

// What can be dragged: your events, and work sessions that are still planned.
const movable = (i) => (i.kind === "session" ? i.status === "planned" : editableEvent(i));
const isAllDay = (i) => Boolean(i.all_day) || new Date(i.end) - new Date(i.start) >= 864e5;

// Move or resize one agenda item, with an Undo that puts it back.
async function moveItem(i, start, end, allDay) {
  const job = (s, e, whole) => {
    if (i.kind === "session") return api.job("session_move", { id: i.id, start: isoUtc(s), end: isoUtc(e) });
    const d1 = isoDay(s), d2 = isoDay(whole ? new Date(e - 1) : e);
    return api.job("event_update", {
      source: i.source, id: i.id, title: i.title,
      date: d2 > d1 ? `${d1} - ${d2}` : d1, time: whole ? "" : `${hm(s)}-${hm(e)}`,
    });
  };
  const before = [new Date(i.start), new Date(i.end), allDay];
  try {
    await job(start, end, allDay);
    toast(t("moved"), "ok", { label: t("undo"), run: async () => { await job(...before); dispatchEvent(new Event("sb:changed")); } });
  } catch (err) { toast(err.message, "err"); }
  dispatchEvent(new Event("sb:changed"));
}

views.calendar = async (params) => {
  const view = CAL_VIEWS.includes(params.get("view")) ? params.get("view") : localStorage.getItem("sb.calView") || "week";
  localStorage.setItem("sb.calView", view);
  const anchor = parseDay(params.get("date") || todayIso());
  const today = todayIso();
  // The days shown: one, a Monday-to-Sunday week, or the six weeks around a month.
  const first = view === "day" ? anchor : view === "week" ? mondayOf(anchor) : mondayOf(new Date(anchor.getFullYear(), anchor.getMonth(), 1));
  const count = view === "day" ? 1 : view === "week" ? 7 : 42;
  const days = [...Array(count)].map((_, k) => isoDay(addDays(first, k)));

  main().innerHTML = skeleton();
  const months = [...new Set(days.map((d) => d.slice(0, 7)))];
  const [ranked, ...agendas] = await Promise.all([api.get("tasks", { limit: 300 }), ...months.map((m) => api.get("agenda", { date: `${m}-01`, month: 1 }))]);
  // One list of items: rows repeated across months (a multi-day event) only once.
  const seen = new Set(), items = [];
  for (const a of agendas) for (const i of a.items || []) {
    const key = `${i.kind}|${i.source || ""}|${i.id}|${i.start}`;
    if (!seen.has(key)) { seen.add(key); items.push(i); }
  }
  const dated = new Map();
  for (const x of [...ranked.tasks.filter((x) => x.due), ...agendas.flatMap((a) => a.tasks || [])]) dated.set(x.id, x);
  const deadlines = [...dated.values()];
  const undated = ranked.tasks.filter((x) => !x.due);
  const taskById = (id) => dated.get(Number(id)) || undated.find((x) => x.id === Number(id));

  const go = (v, d) => { location.hash = `#/calendar?view=${v}&date=${isoDay(d)}`; };
  const step = (dir) => go(view, view === "day" ? addDays(anchor, dir) : view === "week" ? addDays(anchor, 7 * dir) : new Date(anchor.getFullYear(), anchor.getMonth() + dir, 1));
  const title = view === "month"
    ? anchor.toLocaleDateString(locale(), { month: "long", year: "numeric" })
    : view === "week"
      ? `${fmtDate(days[0], { day: "numeric", month: "short" })} – ${fmtDate(days[6], { day: "numeric", month: "short", year: "numeric" })}`
      : fmtDate(days[0], { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  const [h0, h1] = dayRange();
  const opt = (from, to, sel) => [...Array(to - from + 1)].map((_, k) => from + k).map((h) => `<option value="${h}" ${h === sel ? "selected" : ""}>${hourLabel(h)}</option>`).join("");

  main().innerHTML = `
  <div class="calendar view-${view}">
    <header class="cal-head">
      <h1>${esc(cap(title))}</h1>
      <div class="cal-move">
        <button class="btn small" id="c-today">${esc(t("goToday"))}</button>
        <button class="ghost small" id="c-prev" aria-label="${esc(t("prev"))}">‹</button>
        <button class="ghost small" id="c-next" aria-label="${esc(t("next"))}">›</button>
      </div>
      <span class="grow"></span>
      ${view !== "month" ? `<label class="cal-range">${esc(t("hoursFrom"))} <select id="c-h0">${opt(0, h1 - 1, h0)}</select> ${esc(t("hoursTo"))} <select id="c-h1">${opt(h0 + 1, 24, h1)}</select></label>` : ""}
      <div class="seg" id="c-views">${CAL_VIEWS.map((v) => `<button data-v="${v}" class="${v === view ? "on" : ""}">${esc(t(`view${cap(v)}`))}</button>`).join("")}</div>
      <button class="btn primary small" id="c-new"><i class="ico ico-plus"></i> ${esc(t("newEvent"))}</button>
    </header>
    <div class="cal-body">
      <div class="cal-main" id="c-main"></div>
      <aside class="cal-side">
        <h2>${esc(t("todo"))} <span class="count">${undated.length}</span></h2>
        <p class="cal-hint">${esc(t("dragHint"))}</p>
        <ul class="tasks" id="c-todo">${undated.map((x) => taskRow(x, { due: false })).join("") || `<li class="empty">${esc(t("noDeadlineTasks"))}</li>`}</ul>
      </aside>
    </div>
  </div>`;

  $("#c-today").onclick = () => go(view, new Date());
  $("#c-prev").onclick = () => step(-1);
  $("#c-next").onclick = () => step(1);
  $$("#c-views button").forEach((b) => (b.onclick = () => go(b.dataset.v, anchor)));
  $("#c-new").onclick = () => openEventForm(view === "day" ? days[0] : days.includes(today) ? today : days[0]);
  const setRange = () => { localStorage.setItem("sb.dayRange", `${$("#c-h0").value}-${$("#c-h1").value}`); views.calendar(params); };
  if ($("#c-h0")) { $("#c-h0").onchange = setRange; $("#c-h1").onchange = setRange; }
  bindTasks($("#c-todo"), undated, () => dispatchEvent(new Event("sb:changed")));

  const root = $("#c-main");
  if (view === "month") drawMonthGrid(root, { days, anchor, today, items, deadlines });
  else drawTimeGrid(root, { days, today, items, deadlines, h0, h1 });

  // Drops shared by every view: a task on a day sets its deadline; a whole-day event
  // dropped on another day moves by that many days.
  root.addEventListener("dragover", (e) => {
    const cell = e.target.closest("[data-drop]");
    if (!cell || !e.dataTransfer.types.some((x) => x === "text/sb-task" || x === "text/sb-ev")) return;
    e.preventDefault();
    $$(".over", root).forEach((x) => x !== cell && x.classList.remove("over"));
    cell.classList.add("over");
  });
  root.addEventListener("dragleave", (e) => { if (!root.contains(e.relatedTarget)) $$(".over", root).forEach((x) => x.classList.remove("over")); });
  root.addEventListener("drop", (e) => {
    const cell = e.target.closest("[data-drop]"); if (!cell) return;
    e.preventDefault(); $$(".over", root).forEach((x) => x.classList.remove("over"));
    const day = cell.dataset.drop;
    const tid = e.dataTransfer.getData("text/sb-task");
    if (tid) { const task = taskById(tid); if (task && task.due !== day) setDue(task, day); return; }
    const n = e.dataTransfer.getData("text/sb-ev");
    if (n !== "") {
      const i = items[Number(n)], whole = wholeEvent(items, i);
      const shift = daysBetween(isoDay(new Date(i.start)), day);
      if (shift) moveItem(i, addDays(whole.start, shift), addDays(whole.end, shift), isAllDay(i));
    }
  });
  root.addEventListener("dragstart", (e) => {
    const el = e.target.closest("[data-drag-task], [data-drag-ev]"); if (!el) return;
    if (el.dataset.dragTask) e.dataTransfer.setData("text/sb-task", el.dataset.dragTask);
    else e.dataTransfer.setData("text/sb-ev", el.dataset.dragEv);
    e.dataTransfer.effectAllowed = "move";
  });
  root.addEventListener("click", (e) => {
    const task = e.target.closest("[data-task]");
    if (task) openTask(taskById(task.dataset.task), () => dispatchEvent(new Event("sb:changed")));
  });
};

// A multi-day event is stored as one row per day: its full span.
function wholeEvent(items, i) {
  const parts = items.filter((x) => x.kind === i.kind && x.source === i.source && (i.source !== "primary" || x.id === i.id) && (i.kind !== "session" || x.id === i.id));
  return {
    start: new Date(parts.reduce((m, x) => (x.start < m ? x.start : m), i.start)),
    end: new Date(parts.reduce((m, x) => (x.end > m ? x.end : m), i.end)),
  };
}
const openItem = (items, i, day) => {
  if (i.kind === "session") return;
  if (editableEvent(i)) { const w = wholeEvent(items, i); openEventForm(day, { ...i, start: w.start.toISOString(), end: w.end.toISOString() }); }
};
const deadlineChip = (x, today) => `<button class="c-chip due ${dueLabel(x.due, today).cls}" data-task="${x.id}" data-drag-task="${x.id}" draggable="true" title="${esc(x.title)}">${esc(x.title)}</button>`;
const eventChip = (i, n) => `<button class="c-chip ${i.kind}" ${movable(i) ? `data-drag-ev="${n}" draggable="true"` : ""} data-n="${n}" title="${esc(i.title)}">${esc(i.title)}</button>`;

// Day and week: a time grid that fits the page (positions are percentages of the hours shown).
function drawTimeGrid(root, { days, today, items, deadlines, h0, h1 }) {
  const span = (h1 - h0) * 60;
  const pct = (m) => `${((m - h0 * 60) / span) * 100}%`;
  const minsOf = (d, day) => (d - parseDay(day)) / 6e4;
  const perDay = days.map((day) => {
    const mine = items.map((i, n) => ({ i, n })).filter(({ i }) => isoDay(new Date(i.start)) === day || (new Date(i.start) < parseDay(day) && new Date(i.end) > parseDay(day)));
    const whole = mine.filter(({ i }) => isAllDay(i));
    const timed = mine.filter(({ i }) => !isAllDay(i)).map(({ i, n }) => ({ i, n, from: Math.max(h0 * 60, minsOf(new Date(i.start), day)), to: Math.min(h1 * 60, minsOf(new Date(i.end), day)) }));
    return { day, whole, timed: lanes(timed.filter((x) => x.to > x.from)), hidden: timed.filter((x) => x.to <= x.from).length, due: deadlines.filter((x) => x.due === day) };
  });
  const now = new Date(), nowMin = now.getHours() * 60 + now.getMinutes();
  const hidden = perDay.reduce((s, d) => s + d.hidden, 0);

  root.innerHTML = `
  <div class="tg" style="--days:${days.length}">
    <div class="tg-head">
      <span class="tg-corner">${hidden ? `<span title="${esc(t("outsideHours", { n: hidden }))}">+${hidden}</span>` : ""}</span>
      ${perDay.map(({ day }) => `<div class="tg-day ${day === today ? "now" : ""}"><a href="#/calendar?view=day&date=${day}"><span>${esc(fmtDate(day, { weekday: "short" }))}</span><b>${parseDay(day).getDate()}</b></a></div>`).join("")}
    </div>
    <div class="tg-allday">
      <span class="tg-corner"></span>
      ${perDay.map(({ day, whole, due }) => `<div class="tg-cell" data-drop="${day}">${due.map((x) => deadlineChip(x, today)).join("")}${whole.map(({ i, n }) => eventChip(i, n)).join("")}</div>`).join("")}
    </div>
    <div class="tg-body">
      <div class="tg-hours">${[...Array(h1 - h0 + 1)].map((_, k) => `<span style="top:${pct((h0 + k) * 60)}">${hourLabel(h0 + k)}</span>`).join("")}</div>
      <div class="tg-cols">
        ${[...Array(h1 - h0 + 1)].map((_, k) => `<i class="tg-line" style="top:${pct((h0 + k) * 60)}"></i>`).join("")}
        ${perDay.map(({ day, timed }) => `<div class="tg-col ${day === today ? "now" : ""}" data-day="${day}" data-drop="${day}">
          ${timed.map(({ i, n, from, to, col, cols }) => `<div class="tg-ev ${i.kind} ${i.status || ""} ${movable(i) ? "movable" : ""} ${to - from < 45 ? "short" : ""}" data-n="${n}"
              style="top:${pct(from)};height:calc(${((to - from) / span) * 100}% - 2px);left:calc(${(col / cols) * 100}% + 1px);width:calc(${100 / cols}% - 3px)"
              title="${esc(`${fmtTime(i.start)} – ${fmtTime(i.end)} · ${i.title}`)}">
              <b>${esc(i.title)}</b><span class="tm">${fmtTime(i.start)} – ${fmtTime(i.end)}</span>${movable(i) ? `<span class="tg-resize"></span>` : ""}</div>`).join("")}
          ${day === today && nowMin > h0 * 60 && nowMin < h1 * 60 ? `<div class="tg-now" style="top:${pct(nowMin)}"></div>` : ""}
        </div>`).join("")}
      </div>
    </div>
  </div>`;

  root.addEventListener("click", (e) => {
    const chip = e.target.closest(".c-chip[data-n]");
    if (chip) openItem(items, items[Number(chip.dataset.n)], chip.closest("[data-drop]").dataset.drop);
  });

  // Pointer drags in the grid: move an event, stretch it from its bottom edge, or draw a new one.
  const cols = $(".tg-cols", root);
  const colEls = $$(".tg-col", root);
  const geometry = () => { const r = cols.getBoundingClientRect(); return { r, w: r.width / days.length }; };
  const minuteAt = (y, r) => h0 * 60 + ((y - r.top) / r.height) * span;
  const colAt = (x, g) => Math.max(0, Math.min(days.length - 1, Math.floor((x - g.r.left) / g.w)));
  cols.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const g = geometry();
    const evEl = e.target.closest(".tg-ev");
    if (evEl) {
      const it = items[Number(evEl.dataset.n)];
      const resize = Boolean(e.target.closest(".tg-resize"));
      const s0 = new Date(it.start), e0 = new Date(it.end);
      const dayIdx = days.indexOf(evEl.closest(".tg-col").dataset.day);
      const sy = e.clientY, sx = e.clientX;
      let moved = false, out = null;
      if (movable(it)) evEl.setPointerCapture(e.pointerId);
      const onMove = (m) => {
        if (!movable(it)) return;
        if (!moved && Math.hypot(m.clientX - sx, m.clientY - sy) < 4) return;
        moved = true; evEl.classList.add("dragging");
        // Times land on the quarter-hour grid, wherever the drag started.
        const raw = ((m.clientY - sy) / g.r.height) * span;
        const onGrid = (d) => { const t0 = d.getHours() * 60 + d.getMinutes(); return snap(t0 + raw) - t0; };
        if (resize) {
          const end = new Date(Math.max(+s0 + SNAP * 6e4, +e0 + onGrid(e0) * 6e4));
          out = [s0, end];
          evEl.style.height = `calc(${((end - s0) / 6e4 / span) * 100}% - 2px)`;
        } else {
          const di = colAt(m.clientX, g) - dayIdx;
          const start = new Date(+addDays(s0, di) + onGrid(s0) * 6e4), end = new Date(+start + (e0 - s0));
          out = [start, end];
          const col = colEls[dayIdx + di];
          if (col && evEl.parentElement !== col) col.append(evEl);
          evEl.style.top = pct(minsOf(start, days[dayIdx + di]));
          evEl.style.left = "1px"; evEl.style.width = "calc(100% - 3px)";
        }
        $(".tm", evEl).textContent = `${fmtTime(out[0])} – ${fmtTime(out[1])}`;
      };
      const onUp = () => {
        evEl.removeEventListener("pointermove", onMove); evEl.removeEventListener("pointerup", onUp);
        if (!moved) return openItem(items, it, days[dayIdx]);
        if (out && (+out[0] !== +s0 || +out[1] !== +e0)) moveItem(it, out[0], out[1], false);
        else evEl.classList.remove("dragging");
      };
      evEl.addEventListener("pointermove", onMove); evEl.addEventListener("pointerup", onUp);
      return;
    }
    const colEl = e.target.closest(".tg-col"); if (!colEl) return;
    // Draw a new event: press on a free slot and drag down; a plain click gives one hour.
    e.preventDefault();
    const day = colEl.dataset.day;
    const a = Math.max(0, Math.floor((minuteAt(e.clientY, g.r) + 3) / SNAP) * SNAP);
    const ghost = document.createElement("div");
    ghost.className = "tg-ev tg-ghost";
    colEl.append(ghost);
    let b = a + 60;
    const paint = () => { ghost.style.top = pct(a); ghost.style.height = `calc(${((b - a) / span) * 100}% - 2px)`; ghost.innerHTML = `<span class="tm">${hm(new Date(+parseDay(day) + a * 6e4))} – ${hm(new Date(+parseDay(day) + b * 6e4))}</span>`; };
    paint();
    colEl.setPointerCapture(e.pointerId);
    const onMove = (m) => { b = Math.max(a + SNAP, Math.ceil(minuteAt(m.clientY, g.r) / SNAP) * SNAP); b = Math.min(b, 24 * 60); paint(); };
    const onUp = () => {
      colEl.removeEventListener("pointermove", onMove); colEl.removeEventListener("pointerup", onUp);
      openEventForm(day, null, a, b);
      // The ghost stays until the form is closed or saved.
      const watch = setInterval(() => { if ($("#drawer").hidden) { ghost.remove(); clearInterval(watch); } }, 200);
    };
    colEl.addEventListener("pointermove", onMove); colEl.addEventListener("pointerup", onUp);
  });
}

// Month: six weeks of days, each with its deadlines first, then what is scheduled.
function drawMonthGrid(root, { days, anchor, today, items, deadlines }) {
  // As many rows as a cell can hold at this window size (a row is about 21px).
  const fit = Math.max(2, Math.floor((root.clientHeight / 6 - 34) / 21));
  const head = days.slice(0, 7).map((d) => `<span class="mg-h">${esc(fmtDate(d, { weekday: "short" }))}</span>`).join("");
  const cells = days.map((day) => {
    const out = parseDay(day).getMonth() !== anchor.getMonth();
    const due = deadlines.filter((x) => x.due === day);
    const evs = items.map((i, n) => ({ i, n })).filter(({ i }) => isoDay(new Date(i.start)) === day)
      .sort((a, b) => Number(isAllDay(b.i)) - Number(isAllDay(a.i)) || a.i.start.localeCompare(b.i.start));
    const all = [...due.map((x) => deadlineChip(x, today)), ...evs.map(({ i, n }) => isAllDay(i) ? eventChip(i, n)
      : `<button class="mg-ev ${i.kind} ${i.status || ""}" data-n="${n}" ${movable(i) ? `data-drag-ev="${n}" draggable="true"` : ""} title="${esc(i.title)}"><span>${fmtTime(i.start)}</span>${esc(i.title)}</button>`)];
    const max = fit;
    return `<div class="mg-cell ${out ? "out" : ""} ${day === today ? "now" : ""}" data-drop="${day}" data-day="${day}">
      <a class="mg-num" href="#/calendar?view=day&date=${day}">${parseDay(day).getDate()}</a>
      ${all.slice(0, all.length > max ? max - 1 : max).join("")}
      ${all.length > max ? `<a class="mg-more" href="#/calendar?view=day&date=${day}">${esc(t("moreItems", { n: all.length - max + 1 }))}</a>` : ""}
    </div>`;
  }).join("");
  root.innerHTML = `<div class="mg"><div class="mg-head">${head}</div><div class="mg-grid">${cells}</div></div>`;
  root.addEventListener("click", (e) => {
    const ev = e.target.closest("[data-n]");
    if (ev) return openItem(items, items[Number(ev.dataset.n)], ev.closest("[data-day]").dataset.day);
    if (e.target.closest("a, [data-task]")) return;
    const cell = e.target.closest(".mg-cell");
    if (cell) openEventForm(cell.dataset.day);
  });
}
