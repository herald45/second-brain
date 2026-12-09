import { useEffect, useMemo, useState } from "react";
import { job, post, type Evening, type LinkedinDraft, type PlanItem } from "../api";
import { useLoad } from "../useLoad";
import Messages from "../Messages";
import { cap } from "./Today";

// What `sb bye` asks, one item at a time: the plan (revision tasks and work sessions), the
// event proposals, the tasks suggested by mail, the proposed tasks. Yes writes (and is
// logged, can be undone with `sb undo`), no rejects, "plus tard" leaves it pending.
// Drafts are only listed: nothing is ever sent.

type Decision =
  | { key: string; type: "plan"; title: string; items: PlanItem[]; info: string[] }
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
  // Plan items ticked (all by default, again after each reload).
  const [ticked, setTicked] = useState<Set<string>>(new Set());
  useEffect(() => setTicked(new Set(e?.plan.items.map((i) => i.key) ?? [])), [e]);

  const queue: Decision[] = useMemo(() => {
    if (!e) return [];
    const out: Decision[] = [];
    if (e.plan.items.length > 0) {
      out.push({
        key: `plan-${e.plan.items.map((i) => i.key).join(",")}`,
        type: "plan",
        title: "le plan",
        items: e.plan.items,
        info: e.plan.info,
      });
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
      if (d.type === "plan") r = yes ? await job("evening_plan", { keys: [...ticked] }) : null;
      else if (d.type === "proposal") r = await job(yes ? "agenda_accept" : "agenda_reject", { ids: [d.id] });
      else if (d.type === "suggestion") r = await job(yes ? "mail_accept" : "mail_reject", { ids: [d.id] });
      else r = await job("task_status", { id: d.id, version: d.version, status: yes ? "open" : "cancelled" });
      const msgs = (r?.result?.messages as string[] | undefined) ?? [];
      const what = d.type === "plan" ? `plan : ${ticked.size} élément(s) sur ${d.items.length}` : short(d.title);
      setLog((l) => [{ text: `${yes ? "✔" : "✕"} ${what}${msgs.length ? " — " + msgs.join(" · ") : ""}`, ok: true }, ...l]);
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
                <PlanChoice items={current.items} info={current.info} ticked={ticked} setTicked={setTicked} />
              ) : (
                <div className="decide-title">{current.title}</div>
              )}
              {current.type === "suggestion" && <div className="meta">mail « {current.from} »</div>}
              {current.type === "proposal" && <div className="meta">depuis : {origin(current.origin)}</div>}
              {current.type === "task" && current.sub && <div className="meta">{current.sub}</div>}
              <div className="actions">
                <button
                  className="primary"
                  disabled={busy || (current.type === "plan" && ticked.size === 0)}
                  onClick={() => answer(current, true)}
                >
                  {current.type === "plan" ? `Appliquer la sélection (${ticked.size})` : "Oui"}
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

          <Messages items={e.messages ?? []} onDone={reload} />

          {e.linkedin.length > 0 && (
            <>
              <h2 className="section">LinkedIn : messages à copier</h2>
              <div className="card list">
                {e.linkedin.map((d) => (
                  <LinkedinReply key={`${d.kind}${d.id}`} d={d} onDone={reload} />
                ))}
                <div className="muted small">
                  LinkedIn ne permet pas de créer de brouillon : copie le texte, relis-le et envoie-le toi-même. Les
                  relances servent à garder le contact, jamais à démarcher.
                </div>
              </div>
            </>
          )}
        </>
      )}
    </section>
  );
}

function why(d: LinkedinDraft): string {
  switch (d.reason) {
    case "event":
      return "relance après une note commune";
    case "silence":
      return `relance, dernier échange le ${d.detail}`;
    case "anniversary":
      return `relance, connectés depuis ${d.detail}`;
    default:
      return "réponse";
  }
}

// One LinkedIn text (reply or follow-up): copy it, open the conversation, then say whether you sent it.
function LinkedinReply({ d, onDone }: { d: LinkedinDraft; onDone: () => void }) {
  const [copied, setCopied] = useState(false);
  const [err, setErr] = useState("");
  const close = async (action: "sent" | "dismiss") => {
    try {
      await post(`linkedin/${d.kind === "followup" ? "followups" : "drafts"}/${d.id}/${action}`, {});
      onDone();
    } catch (x) {
      setErr(String(x));
    }
  };
  const copy = async () => {
    await navigator.clipboard.writeText(d.body);
    setCopied(true);
  };
  return (
    <div className="row-item">
      <span className="mark">in</span>
      <div className="grow">
        <div>
          {d.peer}
          {d.company && <span className="muted"> · {d.company}</span>}
        </div>
        <div className="meta">
          <span className="pill">{why(d)}</span>
        </div>
        <div className="draft-body">{d.body}</div>
        <div className="actions">
          <button onClick={copy}>{copied ? "Copié" : "Copier"}</button>
          <a className="button" href={d.link} target="_blank" rel="noreferrer">
            Ouvrir la conversation
          </a>
          <button className="ghost" onClick={() => close("sent")}>
            Envoyé
          </button>
          <button className="ghost" onClick={() => close("dismiss")}>
            Ignorer
          </button>
        </div>
        {err && <div className="muted small">{err}</div>}
      </div>
    </div>
  );
}

const GROUPS: [PlanItem["group"], string][] = [
  ["revision", "Révisions avant examen (tâches)"],
  ["session", "Sessions de travail"],
  ["routine", "Routines"],
  ["cancel", "À retirer de l'agenda"],
];

function PlanChoice({
  items,
  info,
  ticked,
  setTicked,
}: {
  items: PlanItem[];
  info: string[];
  ticked: Set<string>;
  setTicked: (s: Set<string>) => void;
}) {
  const toggle = (keys: string[], on: boolean) => {
    const t = new Set(ticked);
    for (const k of keys) if (on) t.add(k);
    else t.delete(k);
    setTicked(t);
  };
  return (
    <div className="plan-choice">
      <div className="muted small">Coche ce que tu veux écrire dans l'agenda. Le reste sera reproposé demain.</div>
      {GROUPS.map(([g, label]) => {
        const list = items.filter((i) => i.group === g);
        if (list.length === 0) return null;
        const keys = list.map((i) => i.key);
        const all = keys.every((k) => ticked.has(k));
        return (
          <fieldset key={g} className="plan-group">
            <legend>
              <label>
                <input type="checkbox" checked={all} onChange={(ev) => toggle(keys, ev.target.checked)} /> {label}{" "}
                <span className="muted">({list.length})</span>
              </label>
            </legend>
            {list.map((i) => (
              <label key={i.key} className={`plan-item ${ticked.has(i.key) ? "" : "off"}`}>
                <input type="checkbox" checked={ticked.has(i.key)} onChange={(ev) => toggle([i.key], ev.target.checked)} />
                <span>{i.text}</span>
              </label>
            ))}
          </fieldset>
        );
      })}
      {info.length > 0 && (
        <ul className="plan-info">
          {info.map((x, n) => (
            <li key={n}>{x}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

const short = (s: string) => (s.length > 70 ? s.slice(0, 69) + "…" : s);
const origin = (o: string) => ({ mail: "un mail", user: "ta demande", plan: "le planificateur" })[o] ?? o;
