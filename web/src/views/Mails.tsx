import { useEffect, useMemo, useState } from "react";
import { get, type Mail } from "../api";
import { ago } from "../time";

export default function Mails() {
  const [data, setData] = useState<{ mails: Mail[]; accounts: string[] } | null>(null);
  const [account, setAccount] = useState("");
  const [days, setDays] = useState(7);
  const [low, setLow] = useState(false);
  const [q, setQ] = useState("");
  const [err, setErr] = useState("");

  useEffect(() => {
    get<{ mails: Mail[]; accounts: string[] }>(`mail?days=${days}${account ? `&account=${account}` : ""}`)
      .then((d) => {
        setData(d);
        setErr("");
      })
      .catch((e) => setErr(e.message));
  }, [account, days]);

  const shown = useMemo(() => {
    const s = q.trim().toLowerCase();
    return (data?.mails ?? []).filter(
      (m) =>
        (low || m.importance !== "low") &&
        (!s || `${m.subject} ${m.from} ${m.summary ?? ""} ${m.category ?? ""}`.toLowerCase().includes(s)),
    );
  }, [data, low, q]);

  return (
    <section>
      <header className="bar">
        <h2>Mails</h2>
        <div className="row">
          <select value={account} onChange={(e) => setAccount(e.target.value)}>
            <option value="">Toutes les boîtes</option>
            {data?.accounts.map((a) => (
              <option key={a} value={a}>
                {a}
              </option>
            ))}
          </select>
          <select value={days} onChange={(e) => setDays(Number(e.target.value))}>
            <option value={2}>2 jours</option>
            <option value={7}>7 jours</option>
            <option value={30}>30 jours</option>
          </select>
        </div>
      </header>
      <div className="row filters">
        <input placeholder="Rechercher…" value={q} onChange={(e) => setQ(e.target.value)} />
        <label className="small">
          <input type="checkbox" checked={low} onChange={(e) => setLow(e.target.checked)} /> peu importants
        </label>
      </div>
      {err && <div className="err">{err}</div>}
      <p className="muted small">Résumés uniquement : le contenu des mails n'est jamais stocké.</p>
      <div className="card list">
        {shown.length === 0 && <div className="muted">Aucun mail.</div>}
        {shown.map((m) => (
          <div key={m.id} className={`mail ${m.importance} ${m.alert ? "alerted" : ""}`}>
            <div className="mhead">
              <span className="from">
                {m.direction === "sent" ? "→ " : ""}
                {m.sensitive ? "(privé)" : m.from.replace(/<.*>/, "").trim() || m.from}
              </span>
              <span className="muted small">{ago(m.received_at)}</span>
            </div>
            <div className="subj">{m.subject || "(sujet masqué)"}</div>
            {m.summary && <div className="sum">{m.summary}</div>}
            <div className="tags">
              <span className="chip">{m.account}</span>
              {m.category && <span className="chip">{m.category}</span>}
              {m.importance === "doubt" && <span className="chip warn">à trier</span>}
              {m.alert && <span className="chip alert">alerte</span>}
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}
