import { useMemo, useState } from "react";
import { job, type Evening } from "../api";
import { useLoad } from "../useLoad";
import { cap } from "./Today";

// What `sb bye` asks, one item at a time: the plan (revision tasks and work sessions), the
// event proposals, the tasks suggested by mail, the proposed tasks. Yes writes (and is
// logged, can be undone with `sb undo`), no rejects, "plus tard" leaves it pending.
// Drafts are only listed: nothing is ever sent.

type Decision =
  | { key: string; type: "plan"; title: string; body: string; version: string }
  | { key: string; type: "proposal"; id: number; title: string; origin: string }
  | { key: string; type: "suggestion"; id: number; title: string; from: string }
  | { key: string; type: "task"; id: number; title: string; version: string; sub: string };

const TYPE_LABEL: Record<Decision["type"], string> = {
  plan: "Agenda : plan proposé",
  proposal: "Proposition d'événement",
  suggestion: "Tâche suggérée par un mail",
  task: "Tâche proposée",
};

export default function EveningView({ onChange }: { onChange: () => void }) {
  const { data: e, error, loading, stale, reload } = useLoad<Evening>("evening", null);
  const [later, setLater] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [log, setLog] = useState<{ text: string; ok: boolean }[]>([]);
  const [counts, setCounts] = useState({ yes: 0, no: 0 });

  const queue: Decision[] = useMemo(() => {
    if (!e) return [];
    const out: Decision[] = [];
    if (!e.plan.empty || e.plan.needs.length > 0) {
      const body = [
        ...(e.plan.needs.length ? ["Révisions avant examen :", ...e.plan.needs.map((n) => "  + " + n)] : []),
        ...(e.plan.diff ? [e.plan.diff.trim()] : []),
      ].join("\n");
      out.push({ key: `plan-${e.plan.version}`, type: "plan", title: "Appliquer ce plan ?", body, version: e.plan.version });
    }
    for (const p of e.proposals) out.push({ key: `p${p.id}`, type: "proposal", id: p.id, title: p.text, origin: p.origin });
    for (const s of e.suggestions)
      out.push({ key: `s${s.id}`, type: "suggestion", id: s.id, title: s.title + (s.date ? ` · ${s.date}` : ""), from: s.mail_subject });
    for (const t of e.proposed)
      out.push({
        key: `t${t.id}`,
        type: "task",
        id: t.id,
        title: t.title,
        version: t.version ?? "",
        sub: [t.due_label, t.project].filter(Boolean).join(" · "),
      });
    return out;
  }, [e]);

  const open = queue.filter((d) => !later.has(d.key));
  const current = open[0];

  async function answer(d: Decision, yes: boolean | null) {
    if (yes === null) {
      setLater(new Set(later).add(d.key));
      return;
    }
    setBusy(true);
    try {
      let r;
      if (d.type === "plan") r = yes ? await job("evening_plan", { version: d.version }) : null;
      else if (d.type === "proposal") r = await job(yes ? "agenda_accept" : "agenda_reject", { ids: [d.id] });
      else if (d.type === "suggestion") r = await job(yes ? "mail_accept" : "mail_reject", { ids: [d.id] });
      else r = await job("task_status", { id: d.id, version: d.version, status: yes ? "open" : "cancelled" });
      const msgs = (r?.result?.messages as string[] | undefined) ?? [];
      setLog((l) => [{ text: `${yes ? "✔" : "✕"} ${short(d.title)}${msgs.length ? " — " + msgs.join(" · ") : ""}`, ok: true }, ...l]);
      setCounts((c) => (yes ? { ...c, yes: c.yes + 1 } : { ...c, no: c.no + 1 }));
      if (d.type === "plan" && !yes) setLater(new Set(later).add(d.key));
      await reload();
      onChange();
    } catch (err) {
      setLog((l) => [{ text: `${short(d.title)} : ${err instanceof Error ? err.message : "échec"}`, ok: false }, ...l]);
      setLater(new Set(later).add(d.key));
    } finally {
      setBusy(false);
    }
  }

  const autoReady = e && e.auto.mode === "dry-run" && e.auto.streak >= e.auto.after;

  return (
    <section className="page">
      <header className="page-head">
        <div>
          <div className="eyebrow">Bonsoir</div>
          <h1>{e ? cap(e.label) : "Ce soir"}</h1>
        </div>
        <button className="ghost" onClick={reload} disabled={loading}>
          {loading ? "…" : "↻"}
        </button>
      </header>
      {stale && e && <div className="hint">Dernière version connue (serveur injoignable).</div>}
      {error && !e && <div className="err">{error}</div>}
      {e && (
        <>
          {e.synthesis ? (
            <blockquote className="advice">{e.synthesis}</blockquote>
          ) : (
            <div className="hint">
              La synthèse du soir s'écrit quand tu lances <code>sb bye</code> (un seul appel au modèle, sans aucun mail).
            </div>
          )}
          {e.pad_waiting > 0 && (
            <a className="hint link-card" href="#pad">
              ✎ {e.pad_waiting} caractère(s) du bloc-notes pas encore rangés → Bloc-notes
            </a>
          )}

          <h2 className="section">
            À valider <span className="muted">{open.length > 0 ? `${open.length} restant(s)` : ""}</span>
          </h2>
          {current ? (
            <article className="card decide" key={current.key}>
              <div className="eyebrow">{TYPE_LABEL[current.type]}</div>
              {current.type === "plan" ? (
                <>
                  <pre className="plan">{current.body}</pre>
                  <div className="muted small">Rien n'est écrit avant ton oui.</div>
                </>
              ) : (
                <div className="decide-title">{current.title}</div>
              )}
              {current.type === "suggestion" && <div className="meta">mail « {current.from} »</div>}
              {current.type === "proposal" && <div className="meta">depuis : {origin(current.origin)}</div>}
              {current.type === "task" && current.sub && <div className="meta">{current.sub}</div>}
              <div className="actions">
                <button className="primary" disabled={busy} onClick={() => answer(current, true)}>
                  {current.type === "plan" ? "Appliquer" : "Oui"}
                </button>
                <button className="danger" disabled={busy} onClick={() => answer(current, false)}>
                  {current.type === "plan" ? "Pas ce soir" : "Non"}
                </button>
                <button className="ghost" disabled={busy} onClick={() => answer(current, null)}>
                  Plus tard
                </button>
              </div>
              {open.length > 1 && (
                <div className="next">
                  Ensuite :{" "}
                  {open
                    .slice(1, 4)
                    .map((d) => short(d.type === "plan" ? "le plan" : d.title))
                    .join(" · ")}
                  {open.length > 4 ? " …" : ""}
                </div>
              )}
            </article>
          ) : (
            <div className="empty">
              {queue.length === 0 ? "Rien à valider ce soir." : "Fini. Le reste est gardé pour plus tard."}
              {later.size > 0 && (
                <button className="link" onClick={() => setLater(new Set())}>
                  Revoir ce que j'ai laissé
                </button>
              )}
            </div>
          )}
          {(counts.yes > 0 || counts.no > 0) && (
            <div className="muted small">
              {counts.yes} accepté(s) · {counts.no} refusé(s) · tout est journalisé et annulable (<code>sb undo</code>)
            </div>
          )}
          {log.length > 0 && (
            <ul className="log">
              {log.slice(0, 8).map((l, i) => (
                <li key={i} className={l.ok ? "" : "err"}>
                  {l.text}
                </li>
              ))}
            </ul>
          )}

          {autoReady && (
            <div className="card tip">
              💡 {e.auto.streak} jours de propositions d'agenda acceptées sans correction. Tu peux passer{" "}
              <code>calendar_writes = "auto"</code> dans <code>[autonomy]</code> : seuls les cas sûrs s'écriraient alors
              seuls (sessions de travail et révisions). Les propositions venues des mails resteraient à valider. Rien ne
              change sans toi.
            </div>
          )}

          <h2 className="section">Brouillons du jour</h2>
          <div className="card list">
            {e.drafts.length === 0 && <div className="empty">Aucun brouillon aujourd'hui.</div>}
            {e.drafts.map((d, i) => (
              <div key={i} className="row-item">
                <span className="mark">✉</span>
                <div className="grow">
                  <div>{d.subject}</div>
                  <div className="meta">
                    <span className="pill">{d.account}</span>
                    {!d.by_app && <span>pas de Second Brain</span>}
                  </div>
                </div>
              </div>
            ))}
            {e.drafts.length > 0 && (
              <div className="muted small">Rien n'est envoyé : relis-les dans Gmail, puis envoie ou supprime.</div>
            )}
          </div>
        </>
      )}
    </section>
  );
}

const short = (s: string) => (s.length > 70 ? s.slice(0, 69) + "…" : s);
const origin = (o: string) => ({ mail: "un mail", user: "ta demande", plan: "le planificateur" })[o] ?? o;
