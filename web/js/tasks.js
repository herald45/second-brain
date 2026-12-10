// Task rows, the edit drawer and the add form (shared with Today), then the Tasks page.
"use strict";

Object.assign(STRINGS.en, { addDue: "deadline", noProject: "No project", newTask: "New task", estimateShort: "Estimate", completed: "Completed" });
Object.assign(STRINGS.fr, { addDue: "échéance", noProject: "Sans projet", newTask: "Nouvelle tâche", estimateShort: "Estimation", completed: "Terminée" });

// ---------------------------------------------------------------- task helpers
function dueChip(due) {
  if (!due) return "";
  const n = daysBetween(todayIso(), due);
  if (n < 0) return `<span class="chip due">${esc(t("agoDays", { n: -n }))}</span>`;
  if (n === 0) return `<span class="chip due">${esc(t("today_"))}</span>`;
  if (n === 1) return `<span class="chip warn">${esc(t("tomorrow"))}</span>`;
  return `<span class="chip ${n <= 3 ? "warn" : ""}">${esc(t("inDays", { n }))}</span>`;
}
// One line per task. `due: false` drops the date when the context already says it
// (a day heading); `cols: true` lays the meta out in fixed columns for the full list.
// The deadline is one click away: the date opens the picker, and a task without one
// shows "+ date" on hover. Rows can be dragged onto a calendar day.
function taskRow(task, { due = true, project = true, cols = false } = {}) {
  const done = task.status === "done";
  const when = done ? (task.completed_at ? `<span class="chip">${esc(fmtDate(task.completed_at.slice(0, 10), { day: "numeric", month: "short" }))}</span>` : "")
    : task.due ? `<span class="set-due" data-act="due" title="${esc(t("due"))}">${dueChip(task.due)}</span>`
    : `<button class="add-due" data-act="due">+ ${esc(t("addDue"))}</button>`;
  const meta = cols
    ? `<span class="c-proj">${task.project ? esc(task.project) : ""}</span><span class="c-est">${task.estimate_min ? `~${fmtMin(task.estimate_min)}` : ""}</span><span class="c-due">${when}</span>`
    : `${project && task.project ? `<span class="chip proj">${esc(task.project)}</span>` : ""}${due || !task.due ? when : ""}`;
  return `<li class="task ${done ? "done" : ""} ${cols ? "cols" : ""}" data-id="${task.id}" draggable="${!done}">
    <span class="prio p${task.priority}" title="p${task.priority}"></span>
    <button class="check" data-act="toggle" title="${esc(done ? t("reopen") : t("done"))}">✓</button>
    <span class="title" data-act="open">${esc(task.title)}</span>${meta}
  </li>`;
}
function bindTasks(root, tasks, refresh) {
  const byId = new Map(tasks.map((x) => [String(x.id), x]));
  root.addEventListener("click", async (e) => {
    const li = e.target.closest(".task"); if (!li) return;
    const task = byId.get(li.dataset.id); if (!task) return;
    const act = e.target.closest("[data-act]")?.dataset.act;
    if (act === "toggle") {
      li.classList.toggle("done");
      try {
        await api.job("task_status", { id: task.id, version: task.version, status: task.status === "done" ? "open" : "done" });
        if (task.status !== "done") toast(t("taskDone"), "ok", { label: t("undo"), run: () => undoLast("task_status") });
      } catch (err) { toast(err.message, "err"); }
      refresh();
    } else if (act === "open") {
      openTask(task, refresh);
    } else if (act === "due") {
      datePop(e.target.closest("[data-act]"), task.due, (d) => setDue(task, d));
    }
  });
  root.addEventListener("dragstart", (e) => {
    const li = e.target.closest(".task[data-id]"); if (!li) return;
    e.dataTransfer.setData("text/sb-task", li.dataset.id);
    e.dataTransfer.effectAllowed = "move";
    li.classList.add("dragging");
  });
  root.addEventListener("dragend", (e) => e.target.closest?.(".task")?.classList.remove("dragging"));
}
function openTask(task, refresh) {
  const body = $("#drawer-body");
  body.innerHTML = `
    <div class="row"><span class="chip">#${task.id}</span>${task.project ? `<span class="chip proj">${esc(task.project)}</span>` : ""}${dueChip(task.due)}</div>
    <div class="field"><label>${esc(t("title"))}</label><input class="input" id="f-title" value="${esc(task.title)}"></div>
    <div class="row">
      <div class="field grow"><label>${esc(t("due"))}</label><input class="input" type="date" id="f-due" value="${esc(task.due || "")}"></div>
      <div class="field grow"><label>${esc(t("priority"))}</label><select class="input" id="f-pri">${[1, 2, 3, 4].map((p) => `<option ${p === task.priority ? "selected" : ""}>${p}</option>`).join("")}</select></div>
      <div class="field grow"><label>${esc(t("estimate"))}</label><input class="input" type="number" min="0" id="f-est" value="${task.estimate_min ?? ""}"></div>
    </div>
    <div class="field"><label>${esc(t("project"))}</label><input class="input" id="f-proj" value="${esc(task.project || "")}"></div>
    <div class="field"><label>${esc(t("notes"))}</label><textarea class="input" rows="4" id="f-notes">${esc(task.notes || "")}</textarea></div>
    ${task.source ? `<p class="sub">${esc(t("source"))}: <a href="#/knowledge?note=${encodeURIComponent(task.source.split(":")[0])}" id="f-src">${esc(task.source)}</a></p>` : ""}
    <div class="row" style="margin-top:18px">
      <button class="btn primary" id="f-save">${esc(t("save"))}</button>
      <span class="grow"></span>
      <button class="btn" id="f-cancel">${esc(t("cancelTask"))}</button>
      <button class="btn" id="f-del" style="color:var(--due)">${esc(t("delete"))}</button>
    </div>`;
  $("#drawer").hidden = false;
  $("#f-src")?.addEventListener("click", closeDrawer);
  $("#f-save").onclick = async () => {
    const est = $("#f-est").value;
    try {
      await api.job("task_edit", {
        id: task.id, version: task.version, title: $("#f-title").value, due: $("#f-due").value || (task.due ? "none" : null),
        priority: Number($("#f-pri").value), est: est === "" ? null : Number(est), project: $("#f-proj").value || null,
        notes: $("#f-notes").value,
      });
      toast(t("saved"), "ok"); closeDrawer(); refresh();
    } catch (err) { toast(err.message, "err"); }
  };
  $("#f-cancel").onclick = async () => {
    try { await api.job("task_status", { id: task.id, version: task.version, status: "cancelled" }); closeDrawer(); refresh(); }
    catch (err) { toast(err.message, "err"); }
  };
  $("#f-del").onclick = async () => {
    if (!confirm(t("confirmDelete"))) return;
    try { await api.job("task_delete", { id: task.id, version: task.version, confirm: true }); closeDrawer(); refresh(); }
    catch (err) { toast(err.message, "err"); }
  };
}



Object.assign(STRINGS.en, {
  listView: "List", boardView: "Board", day: "Today", week: "This week", month: "This month",
  colMaybe: "Maybe", colTodo: "To do", colDone: "Done", dropHere: "Drop a task here",
});
Object.assign(STRINGS.fr, {
  listView: "Liste", boardView: "Tableau", day: "Aujourd'hui", week: "Cette semaine", month: "Ce mois-ci",
  colMaybe: "Peut-être", colTodo: "À faire", colDone: "Fait", dropHere: "Déposer une tâche ici",
});

// The board is the same tasks laid out by status, for one period: today, this week or
// this month (by due date; late open tasks always stay in "To do").
function periodRange(period) {
  const now = parseDay(todayIso());
  if (period === "day") return [todayIso(), todayIso()];
  if (period === "week") { const mon = addDays(now, -((now.getDay() + 6) % 7)); return [isoDay(mon), isoDay(addDays(mon, 6))]; }
  return [isoDay(new Date(now.getFullYear(), now.getMonth(), 1)), isoDay(new Date(now.getFullYear(), now.getMonth() + 1, 0))];
}
function boardColumns(all, period) {
  const [from, to] = periodRange(period);
  const within = (d) => d && d >= from && d <= to;
  return [
    { status: "proposed", name: t("colMaybe"), tasks: all.filter((x) => x.status === "proposed" && x.due && x.due <= to) },
    { status: "open", name: t("colTodo"), tasks: all.filter((x) => x.status === "open" && x.due && x.due <= to) },
    { status: "done", name: t("colDone"), tasks: all.filter((x) => x.status === "done" && (within(x.due) || within((x.completed_at || "").slice(0, 10)))) },
  ];
}
function cardHtml(x) {
  const done = x.status === "done";
  return `<article class="kcard ${done ? "done" : ""}" draggable="true" data-id="${x.id}">
    <div class="kt"><span class="prio-dot p${x.priority}"></span>${esc(x.title)}</div>
    <div class="km">${dueChip(done ? null : x.due)}${x.estimate_min ? `<span class="chip">~${fmtMin(x.estimate_min)}</span>` : ""}${x.project ? `<span class="chip proj">${esc(x.project)}</span>` : ""}</div>
  </article>`;
}
function bindBoard(root, all, refresh) {
  const byId = new Map(all.map((x) => [String(x.id), x]));
  let dragged = null;
  root.addEventListener("dragstart", (e) => {
    const c = e.target.closest(".kcard"); if (!c) return;
    dragged = byId.get(c.dataset.id); c.classList.add("dragging");
    e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", c.dataset.id);
  });
  root.addEventListener("dragend", (e) => { e.target.closest?.(".kcard")?.classList.remove("dragging"); $$(".kcol.over", root).forEach((c) => c.classList.remove("over")); });
  root.addEventListener("dragover", (e) => {
    const col = e.target.closest(".kcol"); if (!col || !dragged) return;
    e.preventDefault();
    $$(".kcol.over", root).forEach((c) => c !== col && c.classList.remove("over"));
    col.classList.add("over");
  });
  root.addEventListener("drop", async (e) => {
    const col = e.target.closest(".kcol"); if (!col || !dragged) return;
    e.preventDefault(); col.classList.remove("over");
    const task = dragged; dragged = null;
    if (task.status === col.dataset.status) return;
    // Move the card right away; the server confirms, then the board redraws.
    const card = $(`.kcard[data-id="${task.id}"]`, root);
    $(".kcards", col).prepend(card); $(".kempty", col)?.remove();
    try {
      await api.job("task_status", { id: task.id, version: task.version, status: col.dataset.status });
      if (col.dataset.status === "done") toast(t("taskDone"), "ok", { label: t("undo"), run: () => undoLast("task_status") });
    } catch (err) { toast(err.message, "err"); }
    refresh();
  });
  root.addEventListener("click", (e) => {
    const c = e.target.closest(".kcard"); if (!c) return;
    const task = byId.get(c.dataset.id); if (task) openTask(task, refresh);
  });
}

views.tasks = async (params) => {
  const mode = params.get("v") || localStorage.getItem("sb.tasksView") || "list";
  localStorage.setItem("sb.tasksView", mode);
  const filter = params.get("f") || "open";
  const period = params.get("p") || "week";
  main().innerHTML = skeleton();
  const board = mode === "board";
  const { tasks: all } = await api.get("tasks", !board && filter === "open" ? { limit: 500 } : { all: 1, limit: 500 });
  const link = (k, v) => { const q = new URLSearchParams(params); q.set(k, v); return `#/tasks?${q}`; };
  const seg = (k, cur, opts) => `<div class="seg">${opts.map(([v, label]) => `<a class="${v === cur ? "on" : ""}" href="${link(k, v)}">${esc(label)}</a>`).join("")}</div>`;
  const head = (count) => `
  <div class="page-head"><div><h1>${esc(t("tasks"))} <span class="count">${count}</span></h1></div>
    <div class="row">
      ${board ? seg("p", period, [["day", t("day")], ["week", t("week")], ["month", t("month")]]) : seg("f", filter, [["open", t("open")], ["all", t("all")], ["done", t("done")]])}
      ${seg("v", mode, [["list", t("listView")], ["board", t("boardView")]])}
      <button class="btn" id="new-task"><i class="ico ico-plus"></i>${esc(t("newTask"))}<kbd>C</kbd></button>
    </div></div>`;
  const refresh = () => views.tasks(params);

  if (board) {
    const cols = boardColumns(all, period);
    main().innerHTML = `${head(cols.reduce((n, c) => n + c.tasks.length, 0))}
    <div class="board" id="board">${cols.map((c) => `
      <section class="kcol" data-status="${c.status}">
        <h2><span class="kdot ${c.status}"></span>${esc(c.name)} <span class="count">${c.tasks.length}</span></h2>
        <div class="kcards scroll">${c.tasks.map(cardHtml).join("") || `<div class="kempty">${esc(t("dropHere"))}</div>`}</div>
      </section>`).join("")}
    </div>`;
    bindBoard($("#board"), all, refresh);
  } else {
    // One list, soonest deadline first; tasks without a date follow in priority order.
    const byDue = (a, b) => (a.due || "9999").localeCompare(b.due || "9999") || a.priority - b.priority;
    const list = filter === "done" ? all.filter((x) => x.status === "done").sort((a, b) => (b.completed_at || "").localeCompare(a.completed_at || ""))
      : (filter === "all" ? all.filter((x) => x.status !== "cancelled") : all.filter((x) => x.status === "open")).sort(byDue);
    main().innerHTML = `${head(list.length)}
    <div class="task-list">
      <div class="task-cols"><span></span><span>${esc(t("title"))}</span><span>${esc(t("project"))}</span><span>${esc(t("estimateShort"))}</span><span>${esc(filter === "done" ? t("completed") : t("due"))}</span></div>
      <ul class="tasks scroll" id="task-list">${list.map((x) => taskRow(x, { cols: true })).join("") || `<li class="empty">${esc(t("noTask"))}</li>`}</ul>
    </div>`;
    bindTasks($("#task-list"), list, refresh);
  }
  $("#new-task").onclick = () => palette.open("task");
};
