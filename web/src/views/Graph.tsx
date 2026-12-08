import { forceCenter, forceCollide, forceLink, forceManyBody, forceSimulation, type Simulation } from "d3-force";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { get, post, type GraphData, type GNode, type Theme } from "../api";
import { day } from "../time";

// Themes › sub-themes › items. Solid line: "fait partie de"; dashed: "lié à".
// Drag the background to move, wheel to zoom, drag a node to pin it, click it to open it.

const KIND: Record<string, string> = {
  area: "Domaine",
  theme: "Thème",
  project: "Projet",
  goal: "Objectif",
  concept: "Notion",
  idea: "Idée",
};

interface SimNode extends GNode {
  x?: number;
  y?: number;
  vx?: number;
  vy?: number;
  fx?: number | null;
  fy?: number | null;
}
interface SimLink {
  source: SimNode | number;
  target: SimNode | number;
  kind: "part_of" | "related";
  why: string | null;
}

const radius = (n: GNode) =>
  (n.kind === "area" ? 15 : n.kind === "theme" ? 11 : n.kind === "project" || n.kind === "goal" ? 9 : 5) +
  Math.min(8, Math.sqrt(n.count));

export default function GraphView() {
  const [data, setData] = useState<GraphData | null>(null);
  const [theme, setTheme] = useState("");
  const [since, setSince] = useState("");
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<number | null>(null);
  const [err, setErr] = useState("");
  const [, setTick] = useState(0);
  const [view, setView] = useState({ x: 0, y: 0, k: 1 });
  const nodes = useRef<SimNode[]>([]);
  const links = useRef<SimLink[]>([]);
  const sim = useRef<Simulation<SimNode, SimLink> | null>(null);
  const svg = useRef<SVGSVGElement>(null);
  const [themes, setThemes] = useState<GNode[]>([]);
  const [size, setSize] = useState({ w: 800, h: 600 });

  useEffect(() => {
    if (!svg.current) return;
    const ro = new ResizeObserver(([e]) => setSize({ w: e.contentRect.width, h: e.contentRect.height }));
    ro.observe(svg.current);
    return () => ro.disconnect();
  }, []);

  const load = useCallback(async () => {
    const qs = new URLSearchParams();
    if (theme) qs.set("theme", theme);
    if (since) qs.set("since", since);
    try {
      const d = await get<GraphData>(`graph${qs.size ? `?${qs}` : ""}`);
      setData(d);
      setErr("");
      if (!theme && !since) setThemes(d.nodes.filter((n) => n.kind === "area" || n.kind === "theme"));
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Erreur");
    }
  }, [theme, since]);

  useEffect(() => {
    load();
  }, [load]);

  // (Re)start the layout when the data changes, keeping known positions.
  useEffect(() => {
    if (!data) return;
    const old = new Map(nodes.current.map((n) => [n.id, n]));
    nodes.current = data.nodes.map((n) => {
      const o = old.get(n.id);
      return { ...n, x: o?.x, y: o?.y, fx: o?.fx, fy: o?.fy };
    });
    links.current = data.edges.map((e) => ({ source: e.source, target: e.target, kind: e.kind, why: e.why }));
    sim.current?.stop();
    const s = forceSimulation<SimNode, SimLink>(nodes.current)
      .force(
        "link",
        forceLink<SimNode, SimLink>(links.current)
          .id((n) => n.id)
          .distance((l) => (l.kind === "part_of" ? 55 : 110))
          .strength((l) => (l.kind === "part_of" ? 0.7 : 0.15)),
      )
      .force("charge", forceManyBody<SimNode>().strength((n) => (n.kind === "area" ? -400 : -140)))
      .force("center", forceCenter(0, 0))
      .force("collide", forceCollide<SimNode>((n) => radius(n) + 4))
      .on("tick", () => setTick((t) => t + 1));
    sim.current = s;
    return () => {
      s.stop();
    };
  }, [data]);

  const match = useMemo(() => {
    const t = q.trim().toLowerCase();
    return t ? new Set(nodes.current.filter((n) => n.name.toLowerCase().includes(t)).map((n) => n.id)) : null;
  }, [q, data]); // eslint-disable-line react-hooks/exhaustive-deps

  const focus = (id: number) => {
    const n = nodes.current.find((x) => x.id === id);
    if (n?.x !== undefined && n.y !== undefined) setView((v) => ({ ...v, x: -n.x! * v.k, y: -n.y! * v.k }));
    setSel(id);
  };

  // Pan, zoom and node drag with pointer events (no extra library).
  const drag = useRef<{ kind: "pan" | "node"; id?: number; sx: number; sy: number; vx: number; vy: number; moved: boolean } | null>(
    null,
  );
  const toWorld = (cx: number, cy: number) => {
    const r = svg.current!.getBoundingClientRect();
    return { x: (cx - r.left - r.width / 2 - view.x) / view.k, y: (cy - r.top - r.height / 2 - view.y) / view.k };
  };
  const onDown = (e: React.PointerEvent, id?: number) => {
    e.stopPropagation();
    (e.target as Element).setPointerCapture(e.pointerId);
    drag.current = { kind: id === undefined ? "pan" : "node", id, sx: e.clientX, sy: e.clientY, vx: view.x, vy: view.y, moved: false };
  };
  const onMove = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    if (Math.abs(e.clientX - d.sx) + Math.abs(e.clientY - d.sy) > 3) d.moved = true;
    if (d.kind === "pan") setView((v) => ({ ...v, x: d.vx + e.clientX - d.sx, y: d.vy + e.clientY - d.sy }));
    else if (d.moved) {
      const n = nodes.current.find((x) => x.id === d.id);
      const p = toWorld(e.clientX, e.clientY);
      if (n) {
        n.fx = p.x;
        n.fy = p.y;
        sim.current?.alphaTarget(0.2).restart();
      }
    }
  };
  const onUp = () => {
    const d = drag.current;
    drag.current = null;
    sim.current?.alphaTarget(0);
    if (d?.kind === "node" && !d.moved && d.id !== undefined) setSel(d.id);
  };
  const onWheel = (e: React.WheelEvent) => {
    const k = Math.min(4, Math.max(0.2, view.k * (e.deltaY < 0 ? 1.12 : 1 / 1.12)));
    setView((v) => ({ x: (v.x * k) / v.k, y: (v.y * k) / v.k, k }));
  };

  async function decide(id: number, accept: boolean) {
    try {
      await post(`graph/proposals/${id}/${accept ? "accept" : "reject"}`, {});
      await load();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Erreur");
    }
  }

  const byId = new Map(nodes.current.map((n) => [n.id, n]));
  const end = (x: SimNode | number) => (typeof x === "number" ? byId.get(x) : x);
  const neighbours = useMemo(() => {
    if (sel === null) return null;
    const s = new Set([sel]);
    for (const l of links.current) {
      const a = end(l.source)?.id;
      const b = end(l.target)?.id;
      if (a === sel && b !== undefined) s.add(b);
      if (b === sel && a !== undefined) s.add(a);
    }
    return s;
  }, [sel, data]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <div className="graph">
      <header className="bar">
        <h2>Graphe</h2>
        <select value={theme} onChange={(e) => setTheme(e.target.value)}>
          <option value="">Tous les thèmes</option>
          {themes.map((t) => (
            <option key={t.id} value={t.id}>
              {t.kind === "area" ? t.name : `  ${t.name}`}
            </option>
          ))}
        </select>
        <label className="muted small">
          depuis <input type="date" value={since} onChange={(e) => setSince(e.target.value)} />
        </label>
        <input
          className="search"
          placeholder="Rechercher…"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && match?.size) focus([...match][0]);
          }}
        />
        <span className="muted small">
          {data ? `${data.nodes.length} nœud(s) · ${data.edges.length} lien(s)` : "…"}
        </span>
      </header>
      {err && <div className="err">{err}</div>}

      {data && data.proposals.length > 0 && (
        <div className="card proposals">
          <h3>Thèmes proposés ({data.proposals.length})</h3>
          <div className="muted small">Le modèle ne crée jamais de thème : accepte-le pour l'ajouter à contexte/themes.md.</div>
          {data.proposals.map((p) => (
            <div key={p.id} className="item">
              <div className="grow">
                <b>{p.name}</b>
                {p.parent && <span className="muted"> · sous {p.parent}</span>}
                <span className="muted small"> · vu {p.seen} fois</span>
              </div>
              <button className="primary" onClick={() => decide(p.id, true)}>
                Accepter
              </button>
              <button onClick={() => decide(p.id, false)}>Refuser</button>
            </div>
          ))}
        </div>
      )}

      <div className="graph-body">
        <svg
          ref={svg}
          className="graph-canvas"
          onPointerDown={(e) => onDown(e)}
          onPointerMove={onMove}
          onPointerUp={onUp}
          onWheel={onWheel}
        >
          <g transform={`translate(${size.w / 2},${size.h / 2})`}>
            <g transform={`translate(${view.x},${view.y}) scale(${view.k})`}>
              {links.current.map((l, i) => {
                const a = end(l.source);
                const b = end(l.target);
                if (a?.x === undefined || b?.x === undefined) return null;
                const dim = neighbours && !(neighbours.has(a.id) && neighbours.has(b.id));
                return (
                  <line
                    key={i}
                    x1={a.x}
                    y1={a.y}
                    x2={b.x}
                    y2={b.y}
                    className={`edge ${l.kind} ${dim ? "dim" : ""}`}
                  >
                    <title>{l.kind === "part_of" ? `${a.name} fait partie de ${b.name}` : `${a.name} lié à ${b.name}${l.why ? ` (${l.why})` : ""}`}</title>
                  </line>
                );
              })}
              {nodes.current.map((n) => {
                if (n.x === undefined || n.y === undefined) return null;
                const dim = (neighbours && !neighbours.has(n.id)) || (match && !match.has(n.id));
                const big = n.kind === "area" || n.kind === "theme" || match?.has(n.id) || sel === n.id;
                return (
                  <g
                    key={n.id}
                    transform={`translate(${n.x},${n.y})`}
                    className={`gnode k-${n.kind} ${dim ? "dim" : ""} ${sel === n.id ? "on" : ""} ${n.sensitive ? "sensitive" : ""}`}
                    onPointerDown={(e) => onDown(e, n.id)}
                  >
                    <circle r={radius(n)} />
                    {(big || view.k > 1.4) && (
                      <text y={-radius(n) - 4} textAnchor="middle">
                        {n.sensitive ? `🔒 ${n.name}` : n.name}
                      </text>
                    )}
                    <title>{`${KIND[n.kind] ?? n.kind} · ${n.count} élément(s)${n.open_tasks ? ` · ${n.open_tasks} tâche(s)` : ""}`}</title>
                  </g>
                );
              })}
            </g>
          </g>
        </svg>
        {sel !== null && <Panel id={sel} close={() => setSel(null)} pick={focus} />}
      </div>
      <div className="legend muted small">
        {Object.entries(KIND).map(([k, l]) => (
          <span key={k}>
            <i className={`dot k-${k}`} /> {l}
          </span>
        ))}
        <span>── fait partie de</span>
        <span>┄┄ lié à</span>
      </div>
    </div>
  );
}

function Panel({ id, close, pick }: { id: number; close: () => void; pick: (id: number) => void }) {
  const [t, setT] = useState<(Theme & { deadlines: Theme["tasks"]; sensitive: boolean }) | null>(null);
  const [err, setErr] = useState("");
  useEffect(() => {
    setT(null);
    get<Theme & { deadlines: Theme["tasks"]; sensitive: boolean }>(`node/${id}`)
      .then(setT)
      .catch((e) => setErr(e.message));
  }, [id]);
  return (
    <aside className="card graph-panel">
      <button className="link close" onClick={close}>
        ✕
      </button>
      {err && <div className="err">{err}</div>}
      {!t && !err && <div className="muted">Chargement…</div>}
      {t && (
        <>
          <div className="muted small">{KIND[t.kind] ?? t.kind}</div>
          <h3>{t.sensitive ? `🔒 ${t.name}` : t.name}</h3>
          {t.summary && <p className="muted">{t.summary}</p>}
          <Refs title="Fait partie de" list={t.parents} pick={pick} />
          <Refs title="Contient" list={t.children} pick={pick} />
          <Refs title="Lié à" list={t.related} pick={pick} />
          {t.deadlines.length > 0 && (
            <>
              <h4>Échéances</h4>
              {t.deadlines.map((d) => (
                <div key={d.id} className="item small">
                  <span className="grow">{d.title}</span>
                  {d.due && <span className="muted">{day(d.due)}</span>}
                </div>
              ))}
            </>
          )}
          {t.tasks.length > 0 && (
            <>
              <h4>Tâches</h4>
              {t.tasks.map((d) => (
                <div key={d.id} className="item small">
                  <span className="grow">{d.title}</span>
                  {d.due && <span className="muted">{day(d.due)}</span>}
                </div>
              ))}
            </>
          )}
          {t.memories.length > 0 && (
            <>
              <h4>Notes ({t.memories.length})</h4>
              {t.memories.slice(0, 60).map((m) => (
                <div key={m.id} className="mem small">
                  {m.content}
                  {m.date && <span className="muted"> · {day(m.date)}</span>}
                </div>
              ))}
            </>
          )}
        </>
      )}
    </aside>
  );
}

function Refs({ title, list, pick }: { title: string; list: { id: number; name: string }[]; pick: (id: number) => void }) {
  if (!list.length) return null;
  return (
    <div className="refs">
      <span className="muted small">{title} : </span>
      {list.map((r) => (
        <button key={r.id} className="chip" onClick={() => pick(r.id)}>
          {r.name}
        </button>
      ))}
    </div>
  );
}
