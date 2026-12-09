// Messages written by `sb hello`, `sb bye` and `sb draft`: Slack, Teams, LinkedIn or other
// texts to copy, and mails waiting for their Gmail draft. Nothing is ever sent from here.
import { useState } from "react";
import { post, type Message } from "./api";

const LABEL: Record<string, string> = {
  mail: "Mail",
  slack: "Slack",
  teams: "Teams",
  linkedin: "LinkedIn",
  autre: "Message",
};

export default function Messages({ items, onDone }: { items: Message[]; onDone: () => void }) {
  if (items.length === 0) return null;
  return (
    <>
      <h2 className="section">Messages à envoyer</h2>
      <div className="card list">
        {items.map((m) => (
          <Row key={m.id} m={m} onDone={onDone} />
        ))}
        <div className="muted small">
          Rien n'est envoyé seul : copie le texte, relis-le et envoie-le toi-même, puis marque-le « Envoyé ».
        </div>
      </div>
    </>
  );
}

function Row({ m, onDone }: { m: Message; onDone: () => void }) {
  const [copied, setCopied] = useState(false);
  const [err, setErr] = useState("");
  const close = async (action: "sent" | "dismiss") => {
    try {
      await post(`messages/${m.id}/${action}`, {});
      onDone();
    } catch (x) {
      setErr(String(x));
    }
  };
  const copy = async () => {
    await navigator.clipboard.writeText(m.subject ? `${m.subject}\n\n${m.text}` : m.text);
    setCopied(true);
  };
  const waiting = m.channel === "mail" && m.status === "waiting";
  return (
    <div className="row-item">
      <span className="mark">{m.channel === "mail" ? "✉" : "💬"}</span>
      <div className="grow">
        <div>
          {LABEL[m.channel] ?? "Message"} · {m.to ?? "[à compléter]"}
        </div>
        <div className="meta">
          {m.subject && <span>Objet : {m.subject}</span>}
          {m.account && m.channel === "mail" && <span className="pill">{m.account}</span>}
          {waiting && <span>brouillon Gmail en attente</span>}
        </div>
        <div className="draft-body">{m.text}</div>
        <div className="actions">
          <button onClick={copy}>{copied ? "Copié" : "Copier"}</button>
          <button className="ghost" onClick={() => close("sent")}>
            Envoyé
          </button>
          <button className="ghost" onClick={() => close("dismiss")}>
            Écarter
          </button>
        </div>
        {err && <div className="muted small">{err}</div>}
      </div>
    </div>
  );
}
