import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, get, getToken, job, put, type Pad } from "../api";
import { flushAdds, pendingAdds, putAdd, removeAdd, type QueuedAdd } from "../padQueue";

const CACHE = "sb.pad";

// The bloc-notes: one big text, `vault/inbox/bloc-notes.md`. Online, edit it whole (saved only
// if nobody changed it meanwhile). Online or not, add at the end: additions wait on the device
// until the server answers. "Ranger et pousser" sorts what is below the last "--- traité le"
// line now (tasks, ideas, questions, a journal note read by the 20:00 pass) and pushes the vault.
// The page opens on the new text only; "Voir l'historique" shows the whole file, sorted text included.

/** Where the text still to sort begins: after the last separator (0: nothing sorted yet). */
function freshStart(text: string): number {
  let at = 0;
  let pos = 0;
  for (const l of text.split("\n")) {
    pos += l.length + 1;
    const t = l.trim();
    if (t.startsWith("--- traité le ") && t.endsWith(" ---")) at = Math.min(pos, text.length);
  }
  return at;
}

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
  const [history, setHistory] = useState(false);
  const [sorted, setSorted] = useState<string[] | null>(null);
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

  async function save(): Promise<boolean> {
    if (!pad) return false;
    setBusy(true);
    try {
      const r = await put<{ revision: string }>("pad", { revision: pad.revision, content: text });
      setMsg("Enregistré ✓");
      setConflict(null);
      const p = { ...pad, content: text.endsWith("\n") || !text ? text : text + "\n", revision: r.revision };
      localStorage.setItem(CACHE, JSON.stringify(p));
      setPad(p);
      setText(p.content);
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        // Nothing merged: your version stays here, to copy what you need after reloading.
        setConflict(text);
        setMsg("Le bloc-notes a changé ailleurs. Ta version est gardée ci-dessous ; recharge puis recopie ce qu'il faut.");
      } else setMsg(e instanceof Error ? e.message : "Échec");
      return false;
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

  async function sortAndPush() {
    setBusy(true);
    setSorted(null);
    try {
      if (dirty && !(await save())) return;
      setBusy(true);
      await flushAdds(getToken());
      const r = await job("pad_push", {});
      const res = r.result ?? {};
      setSorted([String(res.summary ?? ""), ...((res.messages as string[] | undefined) ?? [])].filter(Boolean));
      setMsg("");
      await load(true);
    } catch (e) {
      setMsg(e instanceof Error ? e.message : "Échec");
    } finally {
      setBusy(false);
    }
  }

  const cut = freshStart(text);
  const fresh = text.slice(cut).trim().length;
  // The sorted part stays in the file untouched while only the new text is shown.
  const edit = (v: string) => {
    const head = text.slice(0, cut);
    setText(history ? v : head && !head.endsWith("\n") ? `${head}\n${v}` : head + v);
  };

  return (
    <section className="page pad">
      <header className="page-head">
        <div>
          <div className="eyebrow">{fresh > 0 ? `${fresh} caractère(s) à ranger` : "tout est rangé"}</div>
          <h1>Bloc-notes</h1>
        </div>
        <div className="head-actions">
          {online && (
            <button className="ghost" onClick={() => load(true)} disabled={busy}>
              ↻
            </button>
          )}
          <button onClick={() => save()} disabled={!online || !dirty || busy}>
            Enregistrer
          </button>
          <button
            className="primary"
            onClick={sortAndPush}
            disabled={!online || busy || (fresh === 0 && !dirty)}
            title="Tâches, idées et questions rangées maintenant ; le texte libre devient une note du journal ; puis le vault est poussé"
          >
            {busy ? "…" : "Ranger et pousser ⇡"}
          </button>
        </div>
      </header>

      {sorted && (
        <div className="card done-card">
          <b>Rangé ✓</b>
          <ul>
            {sorted.map((l, i) => (
              <li key={i}>{l}</li>
            ))}
          </ul>
          <div className="muted small">Le texte libre sera lu par le modèle au passage de 20 h (aucun appel maintenant).</div>
        </div>
      )}

      <div className="legend">
        <span><code>#thème</code> pour les lignes suivantes</span>
        <span><code>- [ ]</code> tâche</span>
        <span><code>!</code> idée</span>
        <span><code>?</code> question</span>
        <span><code>#système</code> demande pour Second Brain</span>
      </div>

      <div className="card">
        <textarea
          ref={area}
          className="pad-text"
          value={history ? text : text.slice(cut)}
          readOnly={!online}
          onChange={(e) => edit(e.target.value)}
          placeholder={"Écris ici. Reconnu sans modèle :\n#thème  (pour les lignes qui suivent)\n- [ ] une tâche\n! une idée\n? une question\n#système une demande pour Second Brain"}
          spellCheck
        />
        {(cut > 0 || history) && (
          <button className="link" onClick={() => setHistory(!history)}>
            {history ? "Masquer l'historique" : "Voir l'historique (déjà rangé)"}
          </button>
        )}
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
