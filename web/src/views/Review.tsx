import { useCallback, useEffect, useState } from "react";
import { get, job, type Review } from "../api";
import { ago, dayLabel, hm } from "../time";

export default function ReviewView({ onChange }: { onChange: () => void }) {
  const [r, setR] = useState<Review | null>(null);
  const [busy, setBusy] = useState<string>("");
  const [msg, setMsg] = useState<string[]>([]);
  const [err, setErr] = useState("");

  const load = useCallback(async () => {
    try {
      setR(await get<Review>("review"));
      setErr("");
    } catch (e) {
      setErr((e as Error).message);
    }
  }, []);
  useEffect(() => {
    load();
  }, [load]);

  async function act(key: string, kind: string, payload: Record<string, unknown>) {
    setBusy(key);
    try {
      const j = await job(kind, payload);
      setMsg(j.result?.messages ?? []);
    } catch (e) {
      setMsg([`Erreur : ${(e as Error).message}`]);
    }
    setBusy("");
    await load();
    onChange();
  }

  if (err) return <div className="err">{err}</div>;
  if (!r) return <div className="muted">Chargement…</div>;
  const empty = !r.alerts.length && !r.proposals.length && !r.suggestions.length && !r.doubts.length;

  return (
    <section>
      <header className="bar">
        <h2>À valider</h2>
      </header>
      {msg.length > 0 && (
        <div className="note-msg">
          {msg.map((m, i) => (
            <div key={i}>{m}</div>
          ))}
        </div>
      )}
      {empty && <div className="card muted">Rien en attente. 🎉</div>}

      {r.alerts.length > 0 && (
        <div className="card alert">
          <h3>Alertes</h3>
          {r.alerts.map((a, i) => (
            <div key={i}>{a}</div>
          ))}
        </div>
      )}

      {r.proposals.length > 0 && (
        <div className="card">
          <h3>Changements d'agenda</h3>
          {r.proposals.map((p) => (
            <div key={p.id} className="item">
              <div className="grow">
                <div>
                  <span className={`op op-${p.op}`}>
                    {p.op === "create" ? "Ajouter" : p.op === "move" ? "Déplacer" : "Annuler"}
                  </span>{" "}
                  <b>{p.title}</b>
                </div>
                <div className="muted small">
                  {p.start && `${dayLabel(p.start)} ${hm(p.start)}${p.end ? `–${hm(p.end)}` : ""} · `}
                  {p.calendar ?? "agenda à choisir"}
                  {p.origin === "mail" && p.mail_subject && ` · d'après le mail « ${p.mail_subject} »`}
                </div>
                {p.note && <div className="warn small">{p.note}</div>}
              </div>
              <div className="row">
                <button disabled={!!busy} onClick={() => act(`r${p.id}`, "agenda_reject", { ids: [p.id] })}>
                  Refuser
                </button>
                <button
                  className="primary"
                  disabled={!!busy || !p.calendar}
                  onClick={() => act(`a${p.id}`, "agenda_accept", { ids: [p.id] })}
                >
                  {busy === `a${p.id}` ? "…" : "Valider"}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}

      {r.suggestions.length > 0 && (
        <div className="card">
          <h3>Tâches proposées d'après les mails</h3>
          {r.suggestions.map((s) => (
            <div key={s.id} className="item">
              <div className="grow">
                <div>{s.text}</div>
                {s.mail_subject && <div className="muted small">« {s.mail_subject} »</div>}
              </div>
              <div className="row">
                <button disabled={!!busy} onClick={() => act(`sr${s.id}`, "mail_reject", { ids: [s.id] })}>
                  Ignorer
                </button>
                <button
                  className="primary"
                  disabled={!!busy}
                  onClick={() => act(`sa${s.id}`, "mail_accept", { ids: [s.id] })}
                >
                  {busy === `sa${s.id}` ? "…" : "Créer"}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}

      {r.doubts.length > 0 && (
        <div className="card">
          <h3>Mails à trier</h3>
          <p className="muted small">Ta réponse sert de règle pour les prochains mails du même expéditeur.</p>
          {r.doubts.map((m) => (
            <div key={m.id} className="item">
              <div className="grow">
                <div>
                  <b>{m.subject || "(sujet masqué)"}</b>
                </div>
                <div className="muted small">
                  {m.from} · {m.account} · {ago(m.received_at)}
                </div>
              </div>
              <div className="row">
                <button
                  disabled={!!busy}
                  onClick={() => act(`dl${m.id}`, "mail_answer", { id: m.id, importance: "low", scope: "sender" })}
                >
                  Peu important
                </button>
                <button
                  className="primary"
                  disabled={!!busy}
                  onClick={() => act(`dn${m.id}`, "mail_answer", { id: m.id, importance: "normal", scope: "sender" })}
                >
                  À lire
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
