// Today: stats, priorities, schedule, deadlines, recently learned, activity, synthesis.
"use strict";

Object.assign(STRINGS.en, {
  sumStreak: "Day {n} of your writing streak.", sumNoStreak: "No journal yet today.",
  sumTasks: "{n} open tasks.", sumTasksLate: "{n} open tasks, {late} of them late.", sumNoTasks: "Nothing on your list.",
  sumWords: "{n} words written today, {mem} things remembered.", writeJournal: "Write today's journal",
  details: "Details", allDay: "All day",
});
Object.assign(STRINGS.fr, {
  sumStreak: "{n}e jour d'écriture d'affilée.", sumNoStreak: "Pas encore de journal aujourd'hui.",
  sumTasks: "{n} tâches ouvertes.", sumTasksLate: "{n} tâches ouvertes, dont {late} en retard.", sumNoTasks: "Rien sur ta liste.",
  sumWords: "{n} mots écrits aujourd'hui, {mem} choses en mémoire.", writeJournal: "Écrire le journal du jour",
  details: "Détails", allDay: "Toute la journée",
});

views.today = async () => {
  main().innerHTML = skeleton();
  const today = todayIso();
  const [act, ranked, agenda, mem, stats, synth] = await Promise.all([
    api.get("activity"), api.get("tasks", { limit: 50 }), api.get("agenda", { date: today }),
    api.get("memories", { limit: 30 }), api.get("stats"), api.get("synth", { period: "day", date: today }).catch(() => ({})),
  ]);
  const metric = (id) => act.metrics.find((m) => m.id === id)?.days || {};
  const s = streaks(metric("words"));
  const tasks = ranked.tasks;
  const overdue = tasks.filter((x) => x.due && x.due < today).length;
  const soon = tasks.filter((x) => x.due && daysBetween(today, x.due) <= 14).sort((a, b) => a.due.localeCompare(b.due));
  const learned = mem.memories.filter((m) => ["semantic", "knowledge", "idea", "resource", "decision"].includes(m.kind)).slice(0, 7);
  const hour = new Date().getHours();
  const greet = hour < 12 ? t("goodMorning") : hour < 18 ? t("goodAfternoon") : t("goodEvening");
  const items = agenda.items || [];

  // One sentence instead of a row of number tiles: the day at a glance, in words.
  const words = sumDays(metric("words"), 1);
  const summary = [
    s.cur ? t("sumStreak", { n: s.cur }) : t("sumNoStreak"),
    tasks.length ? (overdue ? t("sumTasksLate", { n: tasks.length, late: overdue }) : t("sumTasks", { n: tasks.length })) : t("sumNoTasks"),
    t("sumWords", { n: fmtNum(words), mem: fmtNum(stats.efficiency.active_memories) }),
  ].join(" ");
  const kindName = (k) => ({ semantic: t("knowledgeItems"), knowledge: t("knowledgeItems") })[k] || k[0].toUpperCase() + k.slice(1);

  main().innerHTML = `
  <div class="page-head"><div><h1>${esc(greet)}</h1><p class="lede">${esc(summary)}</p></div>
    <a class="btn" href="#/journal">${esc(t("writeJournal"))}</a></div>
  <div class="today-grid">
    <div class="col">
      <section class="sec"><h2>${esc(t("priorities"))} <span class="count">${tasks.length}</span></h2>
        <ul class="tasks" id="today-tasks">${tasks.slice(0, 9).map((x) => taskRow(x)).join("") || `<li class="empty">${esc(t("noTask"))}</li>`}</ul>
        <div id="today-add"></div></section>
      <section class="sec"><h2>${esc(t("learned"))}</h2>
        ${learned.length ? `<ul class="mem">${learned.map((m) => `<li><span class="glyph" style="background:${kindColor(m.kind)}"></span><div class="body"><div>${esc(m.content)}</div><div class="meta">${esc(kindName(m.kind))}, ${esc(m.date ? fmtDate(m.date, { day: "numeric", month: "short" }) : "")}</div></div></li>`).join("")}</ul>` : `<div class="empty">${esc(t("nothingLearned"))}</div>`}
      </section>
    </div>
    <div class="col side">
      <div class="stack">
      <section class="sec"><h2>${esc(t("schedule"))}</h2>
        ${items.length ? `<ul class="timeline">${items.map((i) => `<li><span class="when">${i.all_day ? esc(t("allDay")) : `${fmtTime(i.start)}–${fmtTime(i.end)}`}</span><span class="what ${i.kind}">${esc(i.title)}</span></li>`).join("")}</ul>` : `<div class="empty">${esc(t("nothingPlanned"))}</div>`}
      </section>
      <section class="sec"><h2>${esc(t("deadlines"))}</h2>
        ${soon.length ? `<ul class="timeline">${soon.slice(0, 6).map((x) => `<li><span class="when">${esc(fmtDate(x.due, { day: "numeric", month: "short" }))}</span><span class="what ${x.due <= today ? "deadline" : ""}">${esc(x.title)}</span></li>`).join("")}</ul>` : `<div class="empty">${esc(t("noDeadline"))}</div>`}
      </section>
      </div>
      <div class="stack">
      <section class="sec"><h2>${esc(t("activity"))}<a class="right" href="#/activity">${esc(t("details"))}</a></h2>
        ${heatmap(metric("activity"), 18)}
      </section>
      <section class="sec"><h2>${esc(t("synthesis"))}<button class="ghost small right" id="gen-synth">${esc(synth.content ? t("regenerate") : t("generate"))}</button></h2>
        <div class="md" id="synth-body">${synth.content ? md(synth.content.replace(/^# .*\n/, "")) : `<div class="empty">${esc(t("noSynthesis"))}</div>`}</div>
      </section>
      </div>
    </div>
  </div>`;
  const refresh = () => views.today();
  bindTasks($("#today-tasks"), tasks, refresh);
  $("#today-add").append(addTaskForm(refresh));
  $("#gen-synth").onclick = async (e) => {
    e.target.disabled = true; e.target.innerHTML = '<span class="spin"></span>';
    try { const r = await api.job("synth", { period: "day", date: today, force: !!synth.content }); $("#synth-body").innerHTML = r.markdown ? md(r.markdown.replace(/^# .*\n/, "")) : `<div class="empty">—</div>`; }
    catch (err) { toast(err.message, "err"); }
    e.target.disabled = false; e.target.textContent = t("regenerate");
  };
};

