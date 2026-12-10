// Activity: three metrics over the year, the last 30 days and model usage, in one screen.
"use strict";

Object.assign(STRINGS.en, { lastYear: "Last 12 months" });
Object.assign(STRINGS.fr, { lastYear: "12 derniers mois" });

views.activity = async () => {
  main().innerHTML = skeleton();
  const [act, stats] = await Promise.all([api.get("activity"), api.get("stats")]);
  // Three views of the same year: anything written or done, words, tasks completed.
  const metrics = ["activity", "words", "done"].map((id) => act.metrics.find((x) => x.id === id)).filter(Boolean);
  let current = "activity";
  const render = () => {
    const m = metrics.find((x) => x.id === current) || metrics[0];
    const s = streaks(m.days);
    const last30 = [...Array(30)].map((_, i) => m.days[isoDay(addDays(new Date(), i - 29))] || 0);
    const max = Math.max(1, ...last30);
    const u = stats.usage;
    const tot = u.reduce((a, r) => ({ calls: a.calls + r.calls, i: a.i + r.input_tokens, o: a.o + r.output_tokens, c: a.c + (r.cost_usd || 0) }), { calls: 0, i: 0, o: 0, c: 0 });
    main().innerHTML = `
    <div class="page-head"><div><h1>${esc(t("activity"))}</h1></div>
      <div class="seg">${metrics.map((x) => `<button class="${x.id === current ? "on" : ""}" data-m="${x.id}">${esc(x.name)}</button>`).join("")}</div></div>
    <div class="act">
      <div class="stats">
        <div class="stat"><div class="label">${esc(t("streak"))}</div><div class="value">${s.cur}<small>${esc(t("days"))}</small></div><div class="hint">${esc(t("best"))} ${s.best}</div></div>
        <div class="stat"><div class="label">7 ${esc(t("days"))}</div><div class="value">${fmtNum(sumDays(m.days, 7))}<small>${esc(m.unit)}</small></div><div class="hint">${esc(t("today"))}: ${fmtNum(sumDays(m.days, 1))}</div></div>
        <div class="stat"><div class="label">${esc(t("last30"))}</div><div class="value">${fmtNum(sumDays(m.days, 30))}<small>${esc(m.unit)}</small></div><div class="hint">${esc(m.name)}</div></div>
      </div>
      <section class="sec"><h2>${esc(t("lastYear"))}</h2>${heatmap(m.days, 53, true)}</section>
      <div class="act-bottom">
        <section class="sec"><h2>${esc(t("last30"))}</h2><div class="bars">${last30.map((v, i) => `<span style="height:${(v / max) * 100}%" title="${esc(fmtDate(isoDay(addDays(new Date(), i - 29)), { day: "numeric", month: "short" }))}: ${v}"></span>`).join("")}</div></section>
        <section class="sec"><h2>${esc(t("usage"))}<span class="right">$${tot.c.toFixed(4)} · ${fmtNum(tot.calls)} ${esc(t("calls"))}</span></h2>
          <div class="scroll"><table><thead><tr><th>${esc(t("purpose"))}</th><th class="num">${esc(t("calls"))}</th><th class="num">${esc(t("tokensIn"))}</th><th class="num">${esc(t("tokensOut"))}</th><th class="num">${esc(t("cost"))}</th></tr></thead>
          <tbody>${u.map((r) => `<tr><td>${esc(r.purpose)}</td><td class="num">${fmtNum(r.calls)}</td><td class="num">${fmtNum(r.input_tokens)}</td><td class="num">${fmtNum(r.output_tokens)}</td><td class="num">${r.cost_usd != null ? `$${r.cost_usd.toFixed(4)}` : "—"}</td></tr>`).join("") || `<tr><td colspan="5" class="empty">—</td></tr>`}</tbody></table></div></section>
      </div>
    </div>`;
    $$(".seg button").forEach((b) => (b.onclick = () => { current = b.dataset.m; render(); }));
  };
  render();
};

