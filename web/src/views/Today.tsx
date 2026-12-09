import type { AgendaEntry, Today } from "../api";
import Messages from "../Messages";
import { useLoad } from "../useLoad";
import TaskDone from "../TaskDone";

// What `sb hello` shows, read from the server without syncing and without the model:
// the important items first, then the agenda, deadlines and mail as counts (never a list).

const KIND_ICON: Record<string, string> = {
  évaluation: "✍",
  présentation: "🎤",
  "rendez-vous": "👥",
  rendu: "📦",
};

export default function TodayView() {
  const { data: t, error, loading, stale, reload } = useLoad<Today>("today", (d) => ({
    ...d,
    mail: { ...d.mail, alerts: [] },
    // Message texts may quote mail: never kept on the device.
    messages: [],
  }));

  return (
    <section className="page">
      <header className="page-head">
        <div>
          <div className="eyebrow">Bonjour</div>
          <h1>{t ? cap(t.label) : "Aujourd'hui"}</h1>
        </div>
        <button className="ghost" onClick={reload} disabled={loading}>
          {loading ? "…" : "↻"}
        </button>
      </header>
      {stale && t && <div className="hint">Dernière version connue (serveur injoignable).</div>}
      {error && !t && <div className="err">{error}</div>}
      {t && (
        <>
          {t.note && <blockquote className="advice">{t.note}</blockquote>}
          <Messages items={t.messages ?? []} onDone={reload} />

          <h2 className="section">Important</h2>
          {t.important.length === 0 ? (
            <div className="empty">Ni réunion, ni évaluation, ni rendu aujourd'hui.</div>
          ) : (
            <div className="stack">
              {t.important.map((i, n) => (
                <article key={n} className={`card important k-${slug(i.kind)}`}>
                  <div className="imp-time">
                    {i.start ? (
                      <>
                        <b>{i.start}</b>
                        <span>{i.end}</span>
                      </>
                    ) : (
                      <span className="muted">journée</span>
                    )}
                  </div>
                  <div className="grow">
                    <div className="imp-title">
                      <span className="imp-ico">{KIND_ICON[i.kind] ?? "•"}</span> {i.title}
                    </div>
                    <div className="meta">
                      <span className="pill">{i.kind}</span>
                      {i.place && <span>{i.place}</span>}
                    </div>
                    {i.notes.length > 0 && (
                      <ul className="notes">
                        {i.notes.map((x, j) => (
                          <li key={j}>{x}</li>
                        ))}
                      </ul>
                    )}
                  </div>
                </article>
              ))}
            </div>
          )}

          <div className="cols">
            <div>
              <h2 className="section">Agenda du jour</h2>
              <div className="card timeline">
                {t.agenda.length === 0 && <div className="empty">Rien de prévu dans les agendas.</div>}
                {t.agenda.map((e, n) => (
                  <AgendaRow key={n} e={e} />
                ))}
              </div>
            </div>
            <div>
              <h2 className="section">Échéances (7 jours)</h2>
              <div className="card list">
                {t.deadlines.length === 0 && <div className="empty">Rien à rendre cette semaine.</div>}
                {t.deadlines.map((d) => (
                  <div key={d.id} className={`row-item ${d.late ? "late" : ""}`}>
                    <span className="mark">{d.kind === "deadline" ? "📅" : "○"}</span>
                    <div className="grow">
                      <div>{d.title}</div>
                      <div className="meta">
                        {d.due_label && <span>{d.due_label}</span>}
                        {d.rel && <span className={d.late ? "bad" : ""}>{d.rel}</span>}
                        {d.project && <span className="pill">{d.project}</span>}
                      </div>
                      <TaskDone id={d.id} version={d.version} onDone={reload} />
                    </div>
                  </div>
                ))}
              </div>

              <h2 className="section">Mails</h2>
              <div className="card list">
                {t.mail.alerts.map((a, n) => (
                  <div key={`a${n}`} className="row-item alert">
                    <span className="mark">⚠</span>
                    <div className="grow">{a}</div>
                  </div>
                ))}
                {t.mail.due.map((m, n) => (
                  <div key={`d${n}`} className="row-item">
                    <span className="mark">⏳</span>
                    <div className="grow">
                      <div>{m.action}</div>
                      <div className="meta">
                        <span>échéance {m.due ? m.due.slice(8, 10) + "/" + m.due.slice(5, 7) : ""}</span>
                        <span className="pill">{m.category}</span>
                      </div>
                    </div>
                  </div>
                ))}
                {t.mail.requests.map((m, n) => (
                  <div key={`r${n}`} className="row-item">
                    <span className="mark">↩</span>
                    <div className="grow">
                      <div>{m.action}</div>
                      <div className="meta">
                        <span>demande</span>
                        <span className="pill">{m.category}</span>
                      </div>
                    </div>
                  </div>
                ))}
                <div className="counts">
                  <b>{t.mail.total}</b> reçu(s) en 24 h
                  {t.mail.counts.map(([c, n]) => (
                    <span key={c || "_"} className="pill">
                      {c || "à trier"} {n}
                    </span>
                  ))}
                </div>
                {t.mail.doubts + t.mail.suggestions > 0 && (
                  <div className="muted small">
                    À confirmer ce soir : {t.mail.doubts} mail(s) peut-être sans importance · {t.mail.suggestions}{" "}
                    suggestion(s)
                  </div>
                )}
              </div>
            </div>
          </div>
        </>
      )}
    </section>
  );
}

function AgendaRow({ e }: { e: AgendaEntry }) {
  const mark = e.status === "done" ? " ✔" : e.status === "missed" ? " ✗" : "";
  return (
    <div className={`slot s-${e.kind}`}>
      <div className="slot-time">{e.start ? `${e.start}–${e.end}` : "journée"}</div>
      <div className="slot-bar" />
      <div className="grow">
        <div>
          {e.kind === "session" && <span className="muted">travail · </span>}
          {e.title}
          {mark}
          {e.kind === "routine" && <span className="muted"> · routine</span>}
        </div>
        {e.place && <div className="meta">{e.place}</div>}
      </div>
    </div>
  );
}

export const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const slug = (s: string) => s.normalize("NFD").replace(/[^a-z]/gi, "").toLowerCase();
