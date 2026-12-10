// Today, read left to right: tasks with a deadline (soonest first, the alert on the
// row), tasks without one, then the month and the selected day's schedule.
"use strict";

Object.assign(STRINGS.en, {
  sumTasks: "{n} open tasks.", sumTasksLate: "{n} open tasks, {late} late.", sumNoTasks: "Nothing on your list.",
  sumEvents: "{n} things scheduled today.", sumOneEvent: "1 thing scheduled today.", sumFree: "Nothing scheduled today.",
  allDay: "All day", prevMonth: "Previous month", nextMonth: "Next month",
  nothingThatDay: "Nothing scheduled.", todo: "To do", nothingElse: "Every task has a deadline.",
  dueSoon: "Deadlines", noDeadlineSoon: "No task has a deadline.", planShort: "Plan",
  sessionFor: "Work session · due {d}", sessionTip: "Time set aside by Plan to work on this task before its deadline",
});
Object.assign(STRINGS.fr, {
  sumTasks: "{n} tâches ouvertes.", sumTasksLate: "{n} tâches ouvertes, dont {late} en retard.", sumNoTasks: "Rien sur ta liste.",
  sumEvents: "{n} choses prévues aujourd'hui.", sumOneEvent: "1 chose prévue aujourd'hui.", sumFree: "Rien de prévu aujourd'hui.",
  allDay: "Toute la journée", prevMonth: "Mois précédent", nextMonth: "Mois suivant",
  nothingThatDay: "Rien de prévu.", todo: "À faire", nothingElse: "Toutes les tâches ont une échéance.",
  dueSoon: "Échéances", noDeadlineSoon: "Aucune tâche n'a d'échéance.", planShort: "Planifier",
  sessionFor: "Session de travail · échéance {d}", sessionTip: "Temps réservé par Planifier pour avancer sur cette tâche avant son échéance",
});

const dayOf = (iso) => isoDay(new Date(iso));
const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : s);

// A deadline as people say it: "3 d late", "Today", "Tomorrow", "Fri", "15 Jan".
// Its class says how close it is: late, now (today), soon (within a week), later.
function dueLabel(due, today) {
  const n = daysBetween(today, due);
  if (n < 0) return { cls: "late", text: t("agoDays", { n: -n }) };
  if (n === 0) return { cls: "now", text: cap(t("today_")) };
  if (n === 1) return { cls: "soon", text: cap(t("tomorrow")) };
  if (n <= 6) return { cls: "soon", text: cap(fmtDate(due, { weekday: "long" })) };
  return { cls: "later", text: fmtDate(due, { day: "numeric", month: "short" }) };
}
function deadlineRow(x, today) {
  const d = dueLabel(x.due, today);
  return `<li class="task dl ${d.cls}" data-id="${x.id}" draggable="true">
    <span class="prio p${x.priority}"></span>
    <button class="check" data-act="toggle" title="${esc(t("done"))}">✓</button>
    <span class="title" data-act="open">${esc(x.title)}</span>
    <span class="when-tag ${d.cls}" data-act="due" title="${esc(fmtDate(x.due))}">${d.cls === "late" || d.cls === "now" ? '<i class="ico ico-alert"></i>' : ""}${esc(d.text)}</span>
  </li>`;
}

views.today = async () => {
  main().innerHTML = skeleton();
  const today = todayIso();
  const [ranked, month] = await Promise.all([api.get("tasks", { limit: 300 }), api.get("agenda", { date: today, month: 1 })]);
  const tasks = ranked.tasks;
  // Deadlines: every task with a date, soonest first. To do: every task without one.
  const deadlines = tasks.filter((x) => x.due).sort((a, b) => a.due.localeCompare(b.due) || a.priority - b.priority);
  const todo = tasks.filter((x) => !x.due);
  const late = deadlines.filter((x) => x.due < today).length;
  const todayItems = (month.items || []).filter((i) => dayOf(i.start) === today);
  const summary = [
    tasks.length ? (late ? t("sumTasksLate", { n: tasks.length, late }) : t("sumTasks", { n: tasks.length })) : t("sumNoTasks"),
    todayItems.length ? (todayItems.length === 1 ? t("sumOneEvent") : t("sumEvents", { n: todayItems.length })) : t("sumFree"),
  ].join(" ");

  main().innerHTML = `
  <div class="today">
    <header class="today-head">
      <h1>${esc(cap(fmtDate(today)))}</h1>
      <p class="lede">${esc(summary)}</p>
    </header>
    <div class="today-grid">
      <section class="sec col"><h2>${esc(t("dueSoon"))} <span class="count">${deadlines.length}</span></h2>
        <ul class="tasks scroll" id="t-deadlines">${deadlines.map((x) => deadlineRow(x, today)).join("") || `<li class="empty">${esc(t("noDeadlineSoon"))}</li>`}</ul>
      </section>
      <section class="sec col"><h2>${esc(t("todo"))} <span class="count">${todo.length}</span></h2>
        <ul class="tasks scroll" id="t-todo">${todo.map((x) => taskRow(x, { due: false })).join("") || `<li class="empty">${esc(t("nothingElse"))}</li>`}</ul>
      </section>
      <div class="col">
        <section class="sec"><h2><span id="cal-title"></span>
          <span class="right cal-nav"><button class="ghost small" id="cal-prev" aria-label="${esc(t("prevMonth"))}">‹</button><button class="ghost small" id="cal-next" aria-label="${esc(t("nextMonth"))}">›</button></span></h2>
          <div class="cal" id="cal"></div></section>
        <section class="sec fill"><h2><span id="day-title"></span>
          <span class="right day-tools"><button class="ghost small" id="day-view" title="${esc(t("dayView"))}" aria-label="${esc(t("dayView"))}"><i class="ico ico-expand"></i></button><button class="ghost small" id="day-plan" title="${esc(t("planWeek"))}">${esc(t("planShort"))}</button><button class="ghost small" id="day-add" title="${esc(t("newEvent"))}"><i class="ico ico-plus"></i></button></span></h2>
          <ul class="timeline scroll" id="day-list"></ul></section>
      </div>
    </div>
  </div>`;

  const refresh = () => views.today();
  bindTasks($("#t-deadlines"), deadlines, refresh);
  bindTasks($("#t-todo"), todo, refresh);

  // Calendar: one month; a dot where something is planned or due. The day below lists
  // what is scheduled (events, work sessions); deadlines live in the first column.
  let shown = parseDay(today); shown.setDate(1);
  let data = month, selected = today;
  const showDay = (day) => {
    selected = day;
    const items = (data.items || []).filter((i) => dayOf(i.start) === day);
    $("#day-title").textContent = day === today ? t("schedule") : cap(fmtDate(day, { weekday: "long", day: "numeric", month: "long" }));
    // A work session is time Plan set aside for a task: say so, and when the task is due.
    const sessionNote = (i) => {
      if (i.kind !== "session") return "";
      const task = tasks.find((x) => x.id === i.task_id);
      return `<small class="for">${esc(t("sessionFor", { d: task?.due ? fmtDate(task.due, { weekday: "short", day: "numeric", month: "short" }) : "—" }))}</small>`;
    };
    const removable = (i) => i.kind === "session" ? i.status === "planned" : /^(block|sbcal|local):|^primary$/.test(i.source || "");
    // What is due that day leads the day and lights up its row in Deadlines.
    // Other dated items (a declared "deadline" type, say) are due that day too.
    const others = (data.tasks || []).filter((x) => !deadlines.some((d) => d.id === x.id));
    const due = [...deadlines, ...others].filter((x) => x.due === day);
    const dueIds = new Set(due.map((x) => String(x.id)));
    $$("#t-deadlines .task").forEach((li) => li.classList.toggle("hl", dueIds.has(li.dataset.id)));
    $("#t-deadlines .task.hl")?.scrollIntoView({ block: "nearest" });
    const dueRows = due.map((x) => `<li class="due-row ${dueLabel(x.due, today).cls}" data-task="${x.id}"><span class="when"><i class="ico ico-alert"></i></span><span class="what">${esc(x.title)}</span></li>`).join("");
    $("#day-list").innerHTML = dueRows + items.map((i, n) => `<li><span class="when">${i.all_day || new Date(i.end) - new Date(i.start) >= 864e5 ? esc(t("allDay")) : fmtTime(i.start)}</span><span class="what ${i.kind} ${i.status || ""}" ${editableEvent(i) ? `data-ev="${n}"` : ""}${i.kind === "session" ? ` title="${esc(t("sessionTip"))}"` : ""}>${esc(i.title)}${sessionNote(i)}</span>${removable(i) ? `<button class="ghost small rm" data-n="${n}" title="${esc(t("removeEvent"))}">✕</button>` : ""}</li>`).join("")
      || (dueRows ? "" : `<li class="empty">${esc(t("nothingThatDay"))}</li>`);
    $("#day-list").onclick = (e) => {
      const b = e.target.closest(".rm"); if (b) return removeAgendaItem(items[Number(b.dataset.n)]);
      const ev = e.target.closest("[data-ev]");
      if (ev) {
        // The whole event: a multi-day one is stored as one row per day.
        const it = items[Number(ev.dataset.ev)];
        const parts = (data.items || []).filter((x) => x.source === it.source && (it.source !== "primary" || x.id === it.id));
        const start = parts.reduce((m, x) => (x.start < m ? x.start : m), it.start);
        const end = parts.reduce((m, x) => (x.end > m ? x.end : m), it.end);
        return openEventForm(selected, { ...it, start, end });
      }
      const d = e.target.closest("[data-task]"); if (d) openTask(due.find((x) => String(x.id) === d.dataset.task), refresh);
    };
    $$("#cal .d").forEach((c) => c.classList.toggle("sel", c.dataset.day === day));
  };
  const drawMonth = () => {
    $("#cal-title").textContent = cap(shown.toLocaleDateString(locale(), { month: "long", year: "numeric" }));
    const start = addDays(shown, -((shown.getDay() + 6) % 7));
    const marks = new Map();
    for (const i of data.items || []) marks.set(dayOf(i.start), i.kind === "session" ? "work" : "ev");
    for (const x of [...(data.tasks || []), ...tasks]) if (x.due) marks.set(x.due, dueLabel(x.due, today).cls);
    let cells = [...Array(7)].map((_, i) => `<span class="h">${esc(addDays(start, i).toLocaleDateString(locale(), { weekday: "narrow" }))}</span>`).join("");
    for (let i = 0; i < 42; i++) {
      const d = addDays(start, i), k = isoDay(d);
      cells += `<button class="d ${d.getMonth() !== shown.getMonth() ? "out" : ""} ${k === today ? "now" : ""} ${k === selected ? "sel" : ""}" data-day="${k}">${d.getDate()}<i class="${marks.get(k) || ""}"></i></button>`;
    }
    $("#cal").innerHTML = cells;
  };
  const go = async (delta) => {
    shown = new Date(shown.getFullYear(), shown.getMonth() + delta, 1);
    try { data = await api.get("agenda", { date: isoDay(shown), month: 1 }); } catch (err) { toast(err.message, "err"); }
    drawMonth();
  };
  $("#cal").addEventListener("click", (e) => { const b = e.target.closest("[data-day]"); if (b) showDay(b.dataset.day); });
  // Drop a task on a day: that day becomes its deadline.
  const cal = $("#cal");
  cal.addEventListener("dragover", (e) => {
    const d = e.target.closest("[data-day]"); if (!d || !e.dataTransfer.types.includes("text/sb-task")) return;
    e.preventDefault();
    $$("#cal .d.over").forEach((x) => x !== d && x.classList.remove("over"));
    d.classList.add("over");
  });
  cal.addEventListener("dragleave", (e) => e.target.closest?.("[data-day]")?.classList.remove("over"));
  cal.addEventListener("drop", (e) => {
    const d = e.target.closest("[data-day]"); if (!d) return;
    e.preventDefault(); d.classList.remove("over");
    const task = tasks.find((x) => String(x.id) === e.dataTransfer.getData("text/sb-task"));
    if (task && task.due !== d.dataset.day) setDue(task, d.dataset.day);
  });
  $("#day-add").onclick = () => openEventForm(selected);
  // The whole day in the calendar: the button, the day's title, or a double click on a day.
  const openCalendar = (day) => { location.hash = `#/calendar?view=day&date=${day}`; };
  $("#day-view").onclick = () => openCalendar(selected);
  $("#day-title").onclick = () => openCalendar(selected);
  $("#cal").addEventListener("dblclick", (e) => { const b = e.target.closest("[data-day]"); if (b) openCalendar(b.dataset.day); });
  $("#day-plan").onclick = openPlan;
  $("#cal-prev").onclick = () => go(-1);
  $("#cal-next").onclick = () => go(1);
  drawMonth();
  showDay(today);
};
