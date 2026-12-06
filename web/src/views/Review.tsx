import { useCallback, useEffect, useState } from "react";
import { get, job, type Review, type Suggestion } from "../api";
import { day } from "../time";

/** Tasks suggested from mail, to create or set aside. */
export default function ReviewView({ onChange }: { onChange: () => void }) {
  const [list, setList] = useState<Suggestion[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");

  const load = useCallback(async () => {
    try {
      setList((await get<Review>("review")).suggestions);
      setErr("");
    } catch (e) {
      setErr((e as Error).message);
    }
  }, []);
  useEffect(() => {
    load();
  }, [load]);

  async function act(kind: "mail_accept" | "mail_reject", ids: number[]) {
    setBusy(true);
    // Shown as done at once; the server confirms in the background.
    setList((l) => l?.filter((s) => !ids.includes(s.id)) ?? null);
    try {
      await job(kind, { ids });
    } catch (e) {
      setErr((e as Error).message);
      await load();
    }
    setBusy(false);
    onChange();
  }

  if (err) return <div className="err">{err}</div>;
  if (!list) return <div className="muted">Chargement…</div>;

  const groups = new Map<string, Suggestion[]>();
  for (const s of [...list].sort((a, b) => (a.date ?? "9999").localeCompare(b.date ?? "9999"))) {
    const k = s.project ?? "Divers";
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k)!.push(s);
  }

  return (
    <section className="review">
      <header className="bar">
        <h2>À valider</h2>
        <span className="muted">{list.length} tâche{list.length > 1 ? "s" : ""} proposée{list.length > 1 ? "s" : ""} d'après tes mails</span>
      </header>
      {list.length === 0 && <div className="card muted">Rien à valider.</div>}
      {[...groups.entries()].map(([name, items]) => (
        <div key={name} className="card">
          <div className="ghead">
            <h3>{name}</h3>
            <button className="link" disabled={busy} onClick={() => act("mail_reject", items.map((s) => s.id))}>
              tout ignorer
            </button>
          </div>
          {items.map((s) => (
            <div key={s.id} className="item">
              <div className="grow">
                <div>
                  {s.kind === "event" && <span className="tag">événement</span>}
                  {s.title}
                </div>
                <div className="muted small">
                  {s.date && <span className="date">{day(s.date)}</span>}
                  {s.mail_subject && `« ${s.mail_subject} »`}
                </div>
              </div>
              <div className="row">
                <button disabled={busy} onClick={() => act("mail_reject", [s.id])}>
                  Ignorer
                </button>
                <button className="primary" disabled={busy} onClick={() => act("mail_accept", [s.id])}>
                  Créer
                </button>
              </div>
            </div>
          ))}
        </div>
      ))}
    </section>
  );
}
