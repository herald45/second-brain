import { useCallback, useEffect, useState } from "react";
import { get, job, type Task } from "../api";
import { shortDay } from "../time";

export default function Tasks() {
  const [tasks, setTasks] = useState<Task[] | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState("");
  const [err, setErr] = useState("");

  const load = useCallback(async () => {
    try {
      setTasks((await get<{ tasks: Task[] }>("tasks?limit=200")).tasks);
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
      await job(kind, payload);
    } catch (e) {
      setErr((e as Error).message);
    }
    setBusy("");
    await load();
  }

  const groups: [string, Task[]][] = [];
  for (const t of tasks ?? []) {
    const k = t.project ?? "Sans projet";
    const g = groups.find(([n]) => n === k);
    if (g) g[1].push(t);
    else groups.push([k, [t]]);
  }

  return (
    <section>
      <header className="bar">
        <h2>Tâches</h2>
      </header>
      <form
        className="ask"
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) act("add", "task_add", { text }).then(() => setText(""));
        }}
      >
        <input
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Nouvelle tâche : « rendre le rapport vendredi ~2h »"
        />
        <button disabled={!!busy || !text.trim()}>{busy === "add" ? "…" : "Ajouter"}</button>
      </form>
      {err && <div className="err">{err}</div>}
      {tasks && tasks.length === 0 && <div className="card muted">Aucune tâche ouverte.</div>}
      {groups.map(([name, list]) => (
        <div key={name} className="card">
          <h3>{name}</h3>
          {list.map((t) => (
            <div key={t.id} className="item task">
              <button
                className="check"
                title="Terminée"
                disabled={!!busy}
                onClick={() => act(`d${t.id}`, "task_status", { id: t.id, status: "done", version: t.version })}
              >
                {busy === `d${t.id}` ? "…" : ""}
              </button>
              <div className="grow">
                <div>{t.title}</div>
                <div className="muted small">
                  {t.due && <span className="chip">{shortDay(`${t.due}T12:00:00Z`)}</span>}
                  {t.estimate_min ? ` ~${Math.round(t.estimate_min / 6) / 10} h` : ""}
                  {t.planned_min > 0 && ` · ${Math.round(t.planned_min / 6) / 10} h planifiées`}
                </div>
              </div>
            </div>
          ))}
        </div>
      ))}
    </section>
  );
}
