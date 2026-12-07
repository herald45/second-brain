import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, get, getToken, put, type Pad } from "../api";
import { flushAdds, pendingAdds, putAdd, removeAdd, type QueuedAdd } from "../padQueue";

const CACHE = "sb.pad";

// The bloc-notes: one big text, `vault/inbox/bloc-notes.md`. Online, edit it whole (saved only
// if nobody changed it meanwhile). Online or not, add at the end: additions wait on the device
// until the server answers. The 20:00 pass reads what is below the last "--- traité le" line.
export default function PadView({ online, onQueued }: { online: boolean; onQueued: () => void }) {
  const [pad, setPad] = useState<Pad | null>(() => {
    const c = localStorage.getItem(CACHE);
    return c ? (JSON.parse(c) as Pad) : null;
  });
  const [text, setText] = useState(pad?.content ?? "");
  const [add, setAdd] = useState("");
  const [queue, setQueue] = useState<QueuedAdd[]>([]);
  const [msg, setMsg] = useState("");
  const [conflict, setConflict] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const dirty = pad !== null && text !== pad.content;

  const load = useCallback(
    async (force = false) => {
      setQueue(await pendingAdds());
      try {
        const p = await get<Pad>("pad");
        localStorage.setItem(CACHE, JSON.stringify(p));
        setPad(p);
        // Never overwrite what is being typed, unless asked.
        setText((t) => (force || !dirty || t === p.content ? p.content : t));
      } catch (e) {
        if (!(e instanceof ApiError)) setMsg("Hors ligne : dernière version connue affichée.");
      }
    },
    [dirty],
  );

  useEffect(() => {
    load();
  }, [online]); // eslint-disable-line react-hooks/exhaustive-deps

  async function save() {
    if (!pad) return;
    setBusy(true);
    try {
      const r = await put<{ revision: string }>("pad", { revision: pad.revision, content: text });
      setMsg("Enregistré ✓");
      setConflict(null);
      const p = { ...pad, content: text.endsWith("\n") || !text ? text : text + "\n", revision: r.revision };
      localStorage.setItem(CACHE, JSON.stringify(p));
      setPad(p);
      setText(p.content);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        // Nothing merged: your version stays here, to copy what you need after reloading.
        setConflict(text);
        setMsg("Le bloc-notes a changé ailleurs. Ta version est gardée ci-dessous ; recharge puis recopie ce qu'il faut.");
      } else setMsg(e instanceof Error ? e.message : "Échec");
    } finally {
      setBusy(false);
    }
  }

  async function append() {
    const a: QueuedAdd = { id: crypto.randomUUID(), text: add.trim(), created_at: new Date().toISOString() };
    if (!a.text) return;
    await putAdd(a); // on the device first: nothing lost if the network drops now
    setAdd("");
    const left = await flushAdds(getToken());
    setMsg(left === 0 ? "Ajouté ✓" : "Hors ligne : ajout gardé, envoi à la reconnexion.");
    onQueued();
    await load();
  }

  const lines = text.split("\n");
  const sep = lines.map((l) => l.trim().startsWith("--- traité le ")).lastIndexOf(true);
  const fresh = sep < 0 ? text.trim().length : lines.slice(sep + 1).join("\n").trim().length;

  return (
    <section className="pad">
      <header className="bar">
        <h2>Bloc-notes</h2>
        <span className="muted small">
          {fresh > 0 ? `${fresh} caractère(s) à traiter au passage de 20h` : "tout est traité"}
        </span>
        <span className="grow" />
        {online && (
          <button onClick={() => load(true)} disabled={busy}>
            Recharger
          </button>
        )}
        <button className="primary" onClick={save} disabled={!online || !dirty || busy}>
          Enregistrer
        </button>
      </header>

      <div className="card">
        <textarea
          ref={area}
          className="pad-text"
          value={text}
          readOnly={!online}
          onChange={(e) => setText(e.target.value)}
          placeholder={"Écris ici. Reconnu sans modèle :\n#thème  (pour les lignes qui suivent)\n- [ ] une tâche\n! une idée\n? une question\n#système une demande pour Second Brain"}
          spellCheck
        />
        {!online && <div className="muted small">Hors ligne : seul l'ajout en fin de bloc-notes est possible.</div>}
        {msg && <div className="note-msg">{msg}</div>}
      </div>

      <div className="card capture">
        <h3>Ajouter à la fin</h3>
        <textarea
          rows={3}
          value={add}
          onChange={(e) => setAdd(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) append();
          }}
          placeholder="Marche aussi hors ligne (⌘/Ctrl + Entrée)"
        />
        <div className="row">
          <span className="grow" />
          <button className="primary" onClick={append} disabled={!add.trim()}>
            Ajouter
          </button>
        </div>
      </div>

      {queue.length > 0 && (
        <div className="card">
          <h3>Ajouts en attente d'envoi ({queue.length})</h3>
          {queue.map((a) => (
            <div key={a.id} className="item">
              <div className="grow">
                <div>{a.text.slice(0, 160)}</div>
                <div className="muted small">{new Date(a.created_at).toLocaleString("fr-FR")}</div>
                {a.error && <div className="err small">Refusé : {a.error}</div>}
              </div>
              {a.error && (
                <button
                  onClick={async () => {
                    await removeAdd(a.id);
                    load();
                  }}
                >
                  Supprimer
                </button>
              )}
            </div>
          ))}
        </div>
      )}

      {conflict !== null && (
        <div className="card">
          <h3>Ta version non enregistrée</h3>
          <textarea className="pad-text small-pad" readOnly value={conflict} />
          <button className="link" onClick={() => setConflict(null)}>
            Fermer
          </button>
        </div>
      )}
    </section>
  );
}
