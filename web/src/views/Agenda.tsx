import { useCallback, useEffect, useMemo, useState } from "react";
import { get, job, type Week, type WeekItem } from "../api";
import { addDays, dayKey, dayLabel, hm, minutes, setZone, shortDay } from "../time";

const START = 7 * 60; // grid from 7:00
const END = 23 * 60; // to 23:00
const PX = 0.8; // pixels per minute

/** Colour family of an item (calendar kind, routine, session). */
function tone(it: WeekItem): string {
  if (it.type === "session") return "session";
  if (it.type === "routine") return it.calendar.toLowerCase().includes("sport") ? "sport" : "routine";
  return ["course", "school", "exam", "sport", "work", "startup", "perso", "junior", "pro"].includes(it.kind)
    ? it.kind
    : "other";
}

export default function Agenda() {
  const [from, setFrom] = useState(dayKey(new Date()));
  const [week, setWeek] = useState<Week | null>(null);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState("");
  const [msg, setMsg] = useState<string[]>([]);
  const [ask, setAsk] = useState("");
  const [plan, setPlan] = useState<{ text: string; version: string } | null>(null);

  const load = useCallback(async () => {
    try {
      const w = await get<Week>(`week?date=${from}&days=7`);
      setZone(w.timezone);
      setWeek(w);
      setErr("");
    } catch (e) {
      setErr(String((e as Error).message));
    }
  }, [from]);
  useEffect(() => {
    load();
  }, [load]);

  const days = useMemo(() => Array.from({ length: 7 }, (_, i) => addDays(from, i)), [from]);
  const byDay = useMemo(() => {
    const m: Record<string, WeekItem[]> = {};
    for (const it of week?.items ?? []) (m[dayKey(it.start)] ??= []).push(it);
    return m;
  }, [week]);

  async function run(label: string, f: () => Promise<string[]>) {
    setBusy(label);
    setMsg([]);
    try {
      setMsg(await f());
      await load();
    } catch (e) {
      setMsg([`Erreur : ${(e as Error).message}`]);
    } finally {
      setBusy("");
    }
  }

  const today = dayKey(new Date());

  return (
    <section>
      <header className="bar">
        <h2>Agenda</h2>
        <div className="row">
          <button onClick={() => setFrom(addDays(from, -7))}>‹</button>
          <button onClick={() => setFrom(today)}>Aujourd'hui</button>
          <button onClick={() => setFrom(addDays(from, 7))}>›</button>
          <button
            className="primary"
            disabled={!!busy}
            onClick={() =>
              run("plan", async () => {
                const j = await job("plan");
                setPlan(j.result as unknown as { text: string; version: string });
                return [];
              })
            }
          >
            {busy === "plan" ? "…" : "Replanifier"}
          </button>
        </div>
      </header>

      <form
        className="ask"
        onSubmit={(e) => {
          e.preventDefault();
          if (!ask.trim()) return;
          run("ask", async () => {
            const j = await job("agenda_add", { text: ask });
            setAsk("");
            const n = (j.result?.proposals as number[] | undefined)?.length ?? 0;
            return [...(j.result?.messages ?? []), n ? `${n} proposition(s) à valider dans « À valider ».` : "Rien compris : précise le jour et l'heure."];
          });
        }}
      >
        <input
          value={ask}
          onChange={(e) => setAsk(e.target.value)}
          placeholder="Ajouter : « réunion projet jeudi 14h-15h », « décale le TD de mardi à 16h »…"
        />
        <button disabled={!!busy || !ask.trim()}>{busy === "ask" ? "…" : "Proposer"}</button>
      </form>

      {plan && (
        <div className="card plan">
          <pre>{plan.text}</pre>
          <div className="row">
            <button onClick={() => setPlan(null)}>Fermer</button>
            <button
              className="primary"
              disabled={!!busy || plan.text.includes("nothing to change") || plan.text.includes("rien à changer")}
              onClick={() =>
                run("apply", async () => {
                  const j = await job("plan", { apply: true, version: plan.version });
                  setPlan(null);
                  return j.result?.messages ?? ["Plan appliqué."];
                })
              }
            >
              {busy === "apply" ? "…" : "Appliquer"}
            </button>
          </div>
        </div>
      )}
      {msg.length > 0 && (
        <div className="note-msg">
          {msg.map((m, i) => (
            <div key={i}>{m}</div>
          ))}
        </div>
      )}
      {err && <div className="err">{err}</div>}

      {week && week.due.length > 0 && (
        <div className="due">
          <strong>Échéances :</strong>
          {week.due.map((t) => (
            <span key={t.id} className="chip">
              {shortDay(`${t.due}T12:00:00Z`)} · {t.title}
            </span>
          ))}
        </div>
      )}

      {/* Phone: one list per day */}
      <div className="daylist">
        {days.map((d) => (
          <div key={d} className={d === today ? "day today" : "day"}>
            <h3>{dayLabel(`${d}T12:00:00Z`)}</h3>
            {(byDay[d] ?? []).length === 0 && <div className="muted small">Rien de prévu</div>}
            {(byDay[d] ?? []).map((it) => (
              <div key={it.id} className={`ev t-${tone(it)} ${it.status === "done" ? "past" : ""}`}>
                <span className="when">
                  {hm(it.start)}–{hm(it.end)}
                </span>
                <span className="what">{it.title}</span>
                <span className="cal">{it.calendar}</span>
              </div>
            ))}
          </div>
        ))}
      </div>

      {/* Computer: week grid */}
      <div className="grid">
        <div className="hours">
          {Array.from({ length: (END - START) / 60 }, (_, i) => (
            <div key={i} style={{ height: 60 * PX }}>
              {START / 60 + i}h
            </div>
          ))}
        </div>
        {days.map((d) => (
          <div key={d} className={d === today ? "col today" : "col"}>
            <div className="colhead">{shortDay(`${d}T12:00:00Z`)}</div>
            <div className="colbody" style={{ height: (END - START) * PX }}>
              {(byDay[d] ?? []).map((it) => {
                const s = Math.max(minutes(it.start), START);
                const sameDay = dayKey(it.end) === d;
                const e = Math.min(sameDay ? minutes(it.end) : END, END);
                if (e <= s) return null;
                return (
                  <div
                    key={it.id}
                    title={`${hm(it.start)}–${hm(it.end)} ${it.title}\n${it.calendar}`}
                    className={`gev t-${tone(it)} ${it.status === "done" ? "past" : ""}`}
                    style={{ top: (s - START) * PX, height: Math.max((e - s) * PX - 2, 14) }}
                  >
                    <b>{hm(it.start)}</b> {it.title}
                  </div>
                );
              })}
            </div>
          </div>
        ))}
      </div>
      <Legend />
    </section>
  );
}

function Legend() {
  const l: [string, string][] = [
    ["course", "Cours"],
    ["school", "École"],
    ["exam", "Évaluations"],
    ["sport", "Sport"],
    ["routine", "Routines"],
    ["session", "Révision / travail"],
    ["work", "Alternance"],
    ["other", "Autres"],
  ];
  return (
    <div className="legend">
      {l.map(([k, v]) => (
        <span key={k}>
          <i className={`t-${k}`} /> {v}
        </span>
      ))}
    </div>
  );
}
