import type { Goal } from "../api";
import { useLoad } from "../useLoad";
import TaskDone from "../TaskDone";

// The files of vault/objectifs: each goal, its due date and its milestones, with the
// state of the task made from each (the planner places them in the agenda).

export default function GoalsView() {
  const { data, error, loading, stale, reload } = useLoad<{ goals: Goal[] }>("objectives");
  const goals = data?.goals ?? [];

  return (
    <section className="page">
      <header className="page-head">
        <div>
          <div className="eyebrow">Court, moyen et long terme</div>
          <h1>Objectifs</h1>
        </div>
        <button className="ghost" onClick={reload} disabled={loading}>
          {loading ? "…" : "↻"}
        </button>
      </header>
      {stale && data && <div className="hint">Dernière version connue (serveur injoignable).</div>}
      {error && !data && <div className="err">{error}</div>}
      {data && goals.length === 0 && (
        <div className="empty">
          Aucun objectif. Ajoute un fichier dans <code>vault/objectifs/</code> : un en-tête <code>objectif</code>,{" "}
          <code>echeance</code> (AAAA-MM-JJ), <code>projet</code>, puis une section <code>## Jalons</code> avec des
          cases <code>- [ ]</code>.
        </div>
      )}
      <div className="goals">
        {goals.map((g) => {
          const pct = g.total ? Math.round((100 * g.done) / g.total) : 0;
          return (
            <article key={g.file} className="card goal">
              <header className="goal-head">
                <Ring pct={pct} />
                <div className="grow">
                  <h3>{g.name}</h3>
                  <div className="meta">
                    {g.due ? (
                      <>
                        <span>échéance {g.due_label}</span>
                        <span>{g.rel}</span>
                      </>
                    ) : (
                      <span className="warn-text">
                        échéance {g.written_due ? `« ${g.written_due} »` : "non fixée"} : pas de date, rien n'est planifié
                      </span>
                    )}
                    {g.project && <span className="pill">{g.project}</span>}
                  </div>
                </div>
                <div className="goal-count">
                  {g.done}/{g.total}
                </div>
              </header>
              {g.milestones.length > 0 && (
                <ol className="milestones">
                  {g.milestones.map((m, i) => (
                    <li key={i} className={`ms ms-${m.status} ${m.late ? "late" : ""}`}>
                      <span className="ms-dot" />
                      <div className="grow">
                        <div className="ms-title">{m.title}</div>
                        <div className="meta">
                          {m.due_label && <span>{m.due_label}</span>}
                          {m.rel && <span className={m.late ? "bad" : ""}>{m.rel}</span>}
                          {m.status === "cancelled" && <span>annulé</span>}
                          {m.status === "proposed" && <span>proposé</span>}
                          {m.task === null && m.status !== "done" && <span className="muted">pas encore lu</span>}
                        </div>
                        {m.task !== null && m.version && (m.status === "open" || m.status === "proposed") && (
                          <TaskDone id={m.task} version={m.version} onDone={reload} />
                        )}
                      </div>
                    </li>
                  ))}
                </ol>
              )}
              <div className="muted small file">{g.file}</div>
            </article>
          );
        })}
      </div>
    </section>
  );
}

function Ring({ pct }: { pct: number }) {
  const r = 18;
  const c = 2 * Math.PI * r;
  return (
    <svg className="ring" viewBox="0 0 44 44" aria-label={`${pct} %`}>
      <circle cx="22" cy="22" r={r} className="ring-bg" />
      <circle
        cx="22"
        cy="22"
        r={r}
        className="ring-fg"
        strokeDasharray={c}
        strokeDashoffset={c * (1 - pct / 100)}
        transform="rotate(-90 22 22)"
      />
      <text x="22" y="26" textAnchor="middle">
        {pct}%
      </text>
    </svg>
  );
}
