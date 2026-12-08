import { useEffect, useRef, useState } from "react";
import { getToken } from "../api";
import { flush, pending, put, remove, toBase64, type QueuedNote } from "../queue";

const MAX_FILE = 8 * 1024 * 1024;

export default function Capture({ online, onQueued }: { online: boolean; onQueued: () => void }) {
  const [text, setText] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [queue, setQueue] = useState<QueuedNote[]>([]);
  const [msg, setMsg] = useState("");
  const input = useRef<HTMLInputElement>(null);

  const refresh = async () => setQueue(await pending());
  useEffect(() => {
    refresh();
  }, [online]);

  async function save() {
    const big = files.find((f) => f.size > MAX_FILE);
    if (big) return setMsg(`« ${big.name} » dépasse 8 Mo.`);
    const note: QueuedNote = {
      id: crypto.randomUUID(),
      text,
      created_at: new Date().toISOString(),
      attachments: await Promise.all(
        files.map(async (f) => ({ name: f.name, mime: f.type, data: await toBase64(f) })),
      ),
    };
    // Saved on the device first: nothing is lost if the network drops now.
    await put(note);
    setText("");
    setFiles([]);
    const left = await flush(getToken());
    setMsg(left === 0 ? "Note envoyée ✓ (intégrée au prochain passage)" : "Hors ligne : note gardée, envoi à la reconnexion.");
    await refresh();
    onQueued();
  }

  return (
    <section className="page">
      <header className="page-head">
        <div>
          <div className="eyebrow">Marche hors ligne</div>
          <h1>Note rapide</h1>
        </div>
      </header>
      <div className="card capture">
        <textarea
          autoFocus
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Ce que tu veux retenir : une idée, un compte rendu, une tâche, un rendez-vous…"
          rows={8}
        />
        <div className="row">
          <button onClick={() => input.current?.click()}>📎 Fichier / photo</button>
          <input
            ref={input}
            type="file"
            multiple
            hidden
            accept="image/*,application/pdf,text/*,.md,.docx,.pptx,.xlsx"
            onChange={(e) => setFiles([...files, ...Array.from(e.target.files ?? [])].slice(0, 10))}
          />
          <span className="grow" />
          <button className="primary" disabled={!text.trim() && files.length === 0} onClick={save}>
            Enregistrer
          </button>
        </div>
        {files.length > 0 && (
          <div className="tags">
            {files.map((f, i) => (
              <span key={i} className="chip">
                {f.name}{" "}
                <button className="link" onClick={() => setFiles(files.filter((_, j) => j !== i))}>
                  ✕
                </button>
              </span>
            ))}
          </div>
        )}
        {msg && <div className="note-msg">{msg}</div>}
      </div>

      {queue.length > 0 && (
        <div className="card">
          <h3>En attente d'envoi ({queue.length})</h3>
          {queue.map((n) => (
            <div key={n.id} className="item">
              <div className="grow">
                <div>{n.text.slice(0, 120) || `${n.attachments.length} fichier(s)`}</div>
                <div className="muted small">
                  {new Date(n.created_at).toLocaleString("fr-FR")}
                  {n.attachments.length > 0 && ` · ${n.attachments.length} pièce(s) jointe(s)`}
                </div>
                {n.error && <div className="err small">Refusée : {n.error}</div>}
              </div>
              {n.error && (
                <button
                  onClick={async () => {
                    await remove(n.id);
                    refresh();
                  }}
                >
                  Supprimer
                </button>
              )}
            </div>
          ))}
          <button
            onClick={async () => {
              await flush(getToken());
              refresh();
              onQueued();
            }}
          >
            Réessayer maintenant
          </button>
        </div>
      )}
    </section>
  );
}
