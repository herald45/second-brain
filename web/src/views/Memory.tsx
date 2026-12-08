import { forceCollide, forceLink, forceManyBody, forceSimulation, forceX, forceY, type Simulation } from "d3-force";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { get, post, type GNode, type GraphData, type Theme } from "../api";
import { day } from "../time";

// The memory as a network: domains, themes, projects, goals, notions and ideas. A node's size
// grows with what is known about it; solid line = "fait partie de", dashed = "lié à".
// Drag the background to move, wheel or pinch to zoom, drag a node to pin it, click to open.

const KIND: Record<string, { label: string; color: string; base: number }> = {
  area: { label: "Domaine", color: "#6d5efc", base: 16 },
  theme: { label: "Thème", color: "#2f9e8f", base: 11 },
  project: { label: "Projet", color: "#e0803a", base: 9 },
  goal: { label: "Objectif", color: "#d94f70", base: 9 },
  concept: { label: "Notion", color: "#4b8fd6", base: 5 },
  idea: { label: "Idée", color: "#c9a227", base: 5 },
};
const SENSITIVE = "#9aa0aa";

interface N extends GNode {
  x?: number;
  y?: number;
  vx?: number;
  vy?: number;
  fx?: number | null;
  fy?: number | null;
  r: number;
}
interface L {
  source: N;
  target: N;
  kind: "part_of" | "related";
}

const radius = (n: GNode) => (KIND[n.kind]?.base ?? 5) + Math.min(9, Math.sqrt(n.count) * 1.4);

export default function MemoryView() {
  const [data, setData] = useState<GraphData | null>(null);
  const [error, setError] = useState("");
  const [recent, setRecent] = useState(false);
  const [selected, setSelected] = useState<number | null>(null);
  const [detail, setDetail] = useState<(Theme & { deadlines?: Theme["tasks"]; sensitive?: boolean }) | null>(null);
  const [query, setQuery] = useState("");
  const [hidden, setHidden] = useState<Set<string>>(new Set());

  const load = useCallback(async () => {
    try {
      const since = recent ? new Date(Date.now() - 30 * 86_400_000).toISOString().slice(0, 10) : "";
      setData(await get<GraphData>(`graph${since ? `?since=${since}` : ""}`));
      setError("");
    } catch (e) {
      setError(e instanceof Error ? e.message : "Erreur");
    }
  }, [recent]);
  useEffect(() => {
    load();
  }, [load]);

  useEffect(() => {
    if (selected === null) return setDetail(null);
    get<Theme>(`node/${selected}`)
      .then(setDetail)
      .catch(() => setDetail(null));
  }, [selected]);

  const graph = useMemo(() => {
    if (!data) return null;
    const nodes: N[] = data.nodes.filter((n) => !hidden.has(n.kind)).map((n) => ({ ...n, r: radius(n) }));
    const byId = new Map(nodes.map((n) => [n.id, n]));
    const links: L[] = data.edges
      .filter((e) => byId.has(e.source) && byId.has(e.target))
      .map((e) => ({ source: byId.get(e.source)!, target: byId.get(e.target)!, kind: e.kind }));
    const neighbours = new Map<number, Set<number>>();
    for (const l of links) {
      if (!neighbours.has(l.source.id)) neighbours.set(l.source.id, new Set());
      if (!neighbours.has(l.target.id)) neighbours.set(l.target.id, new Set());
      neighbours.get(l.source.id)!.add(l.target.id);
      neighbours.get(l.target.id)!.add(l.source.id);
    }
    return { nodes, links, byId, neighbours };
  }, [data, hidden]);

  const matches = useMemo(() => {
    const q = norm(query.trim());
    if (!q || !graph) return [];
    return graph.nodes.filter((n) => norm(n.name).includes(q)).slice(0, 8);
  }, [query, graph]);

  const counts = useMemo(() => {
    const c: Record<string, number> = {};
    for (const n of data?.nodes ?? []) c[n.kind] = (c[n.kind] ?? 0) + 1;
    return c;
  }, [data]);

  return (
    <section className="memory">
      <div className="graph-wrap">
        <div className="graph-tools">
          <div className="search">
            <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Chercher un thème, un projet…" />
            {matches.length > 0 && (
              <div className="search-results">
                {matches.map((n) => (
                  <button
                    key={n.id}
                    onClick={() => {
                      setSelected(n.id);
                      setQuery("");
                    }}
                  >
                    <span className="dot-kind" style={{ background: KIND[n.kind]?.color }} /> {n.name}
                  </button>
                ))}
              </div>
            )}
          </div>
          <label className="toggle">
            <input type="checkbox" checked={recent} onChange={(e) => setRecent(e.target.checked)} /> 30 derniers jours
          </label>
        </div>
        {error && <div className="err pad-err">{error}</div>}
        {graph && (
          <Network
            graph={graph}
            selected={selected}
            onSelect={setSelected}
          />
        )}
        <div className="legend-kinds">
          {Object.entries(KIND).map(([k, v]) => (
            <button
              key={k}
              className={hidden.has(k) ? "off" : ""}
              onClick={() => {
                const h = new Set(hidden);
                if (h.has(k)) h.delete(k);
                else h.add(k);
                setHidden(h);
              }}
            >
              <span className="dot-kind" style={{ background: v.color }} /> {v.label} {counts[k] ?? 0}
            </button>
          ))}
        </div>
      </div>

      <aside className="panel">
        {detail ? (
          <NodePanel d={detail} onOpen={setSelected} onClose={() => setSelected(null)} />
        ) : (
          <Overview data={data} onChange={load} />
        )}
      </aside>
    </section>
  );
}

// ---- The network, drawn on a canvas ------------------------------------------------------

interface Graph {
  nodes: N[];
  links: L[];
  byId: Map<number, N>;
  neighbours: Map<number, Set<number>>;
}

function Network({ graph, selected, onSelect }: { graph: Graph; selected: number | null; onSelect: (id: number | null) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const view = useRef({ x: 0, y: 0, k: 1 });
  const hover = useRef<N | null>(null);
  const sim = useRef<Simulation<N, L> | null>(null);
  const sel = useRef<number | null>(selected);
  const draw = useRef<() => void>(() => {});
  sel.current = selected;

  useEffect(() => {
    const c = canvas.current!;
    const ctx = c.getContext("2d")!;
    const dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
    const ink = dark ? "#e8e6e1" : "#1d2433";
    const faint = dark ? "rgba(232,230,225,.16)" : "rgba(29,36,51,.14)";

    const resize = () => {
      const r = c.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      c.width = r.width * dpr;
      c.height = r.height * dpr;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (view.current.x === 0 && view.current.y === 0) view.current = { x: r.width / 2, y: r.height / 2, k: 0.9 };
      draw.current();
    };

    draw.current = () => {
      const r = c.getBoundingClientRect();
      const { x, y, k } = view.current;
      ctx.clearRect(0, 0, r.width, r.height);
      ctx.save();
      ctx.translate(x, y);
      ctx.scale(k, k);
      const focus = hover.current?.id ?? sel.current;
      const near = focus !== null ? graph.neighbours.get(focus) ?? new Set<number>() : null;
      const lit = (n: N) => !near || n.id === focus || near.has(n.id);

      for (const l of graph.links) {
        const on = !near || l.source.id === focus || l.target.id === focus;
        ctx.beginPath();
        ctx.setLineDash(l.kind === "related" ? [4, 4] : []);
        ctx.strokeStyle = on && near ? KIND[l.source.kind]?.color ?? ink : faint;
        ctx.globalAlpha = on ? (near ? 0.9 : 1) : 0.25;
        ctx.lineWidth = (l.kind === "part_of" ? 1.4 : 1) / Math.sqrt(k);
        ctx.moveTo(l.source.x!, l.source.y!);
        ctx.lineTo(l.target.x!, l.target.y!);
        ctx.stroke();
      }
      ctx.setLineDash([]);
      for (const n of graph.nodes) {
        const color = n.sensitive ? SENSITIVE : KIND[n.kind]?.color ?? "#888";
        ctx.globalAlpha = lit(n) ? 1 : 0.18;
        ctx.beginPath();
        ctx.arc(n.x!, n.y!, n.r, 0, 2 * Math.PI);
        ctx.fillStyle = color;
        ctx.fill();
        if (n.open_tasks > 0) {
          ctx.lineWidth = 2.5 / k;
          ctx.strokeStyle = dark ? "#1b1d22" : "#fff";
          ctx.stroke();
          ctx.beginPath();
          ctx.arc(n.x!, n.y!, n.r + 3 / k, 0, 2 * Math.PI);
          ctx.lineWidth = 1.5 / k;
          ctx.strokeStyle = color;
          ctx.stroke();
        }
        if (n.id === sel.current) {
          ctx.beginPath();
          ctx.arc(n.x!, n.y!, n.r + 6 / k, 0, 2 * Math.PI);
          ctx.lineWidth = 2 / k;
          ctx.strokeStyle = ink;
          ctx.stroke();
        }
      }
      // Labels: the big nodes always, the others when zoomed in or near the focus.
      ctx.textAlign = "center";
      ctx.textBaseline = "top";
      for (const n of graph.nodes) {
        const big = n.kind === "area" || n.kind === "theme" || n.kind === "project" || n.kind === "goal";
        const show = (near ? lit(n) : big || k > 1.6) || n.id === focus;
        if (!show) continue;
        const size = (n.kind === "area" ? 13 : big ? 11.5 : 10.5) / Math.max(0.75, Math.sqrt(k));
        ctx.font = `${n.kind === "area" ? 650 : 500} ${size}px Inter, system-ui, sans-serif`;
        ctx.globalAlpha = lit(n) ? 1 : 0.3;
        const label = (n.sensitive ? "🔒 " : "") + (n.name.length > 28 ? n.name.slice(0, 27) + "…" : n.name);
        ctx.lineWidth = 3 / k;
        ctx.strokeStyle = dark ? "rgba(20,22,27,.85)" : "rgba(255,255,255,.9)";
        ctx.strokeText(label, n.x!, n.y! + n.r + 3);
        ctx.fillStyle = ink;
        ctx.fillText(label, n.x!, n.y! + n.r + 3);
      }
      ctx.restore();
      ctx.globalAlpha = 1;
    };

    const s = forceSimulation<N, L>(graph.nodes)
      .force(
        "link",
        forceLink<N, L>(graph.links)
          .distance((l) => (l.kind === "part_of" ? 34 + l.source.r + l.target.r : 90))
          .strength((l) => (l.kind === "part_of" ? 0.7 : 0.12)),
      )
      .force("charge", forceManyBody<N>().strength((n) => -60 - n.r * 9))
      .force("collide", forceCollide<N>((n) => n.r + 5))
      .force("x", forceX<N>(0).strength(0.05))
      .force("y", forceY<N>(0).strength(0.05))
      .on("tick", () => draw.current());
    sim.current = s;

    const ro = new ResizeObserver(resize);
    ro.observe(c);
    resize();

    // ---- Pointer: pan, zoom, drag, hover, click ----
    const toWorld = (px: number, py: number) => {
      const { x, y, k } = view.current;
      return { x: (px - x) / k, y: (py - y) / k };
    };
    const pick = (px: number, py: number) => {
      const p = toWorld(px, py);
      let best: N | null = null;
      for (const n of graph.nodes) {
        const d = Math.hypot(n.x! - p.x, n.y! - p.y);
        if (d <= n.r + 4 / view.current.k && (!best || d < Math.hypot(best.x! - p.x, best.y! - p.y))) best = n;
      }
      return best;
    };
    const pointers = new Map<number, { x: number; y: number }>();
    let drag: { node: N | null; sx: number; sy: number; vx: number; vy: number; moved: boolean } | null = null;
    let pinch: { d: number; k: number } | null = null;
    const local = (e: PointerEvent) => {
      const r = c.getBoundingClientRect();
      return { x: e.clientX - r.left, y: e.clientY - r.top };
    };
    const down = (e: PointerEvent) => {
      c.setPointerCapture(e.pointerId);
      const p = local(e);
      pointers.set(e.pointerId, p);
      if (pointers.size === 2) {
        const [a, b] = [...pointers.values()];
        pinch = { d: Math.hypot(a.x - b.x, a.y - b.y), k: view.current.k };
        drag = null;
        return;
      }
      const node = pick(p.x, p.y);
      drag = { node, sx: p.x, sy: p.y, vx: view.current.x, vy: view.current.y, moved: false };
      if (node) {
        node.fx = node.x;
        node.fy = node.y;
        s.alphaTarget(0.2).restart();
      }
    };
    const move = (e: PointerEvent) => {
      const p = local(e);
      if (pointers.has(e.pointerId)) pointers.set(e.pointerId, p);
      if (pinch && pointers.size === 2) {
        const [a, b] = [...pointers.values()];
        zoomAt((a.x + b.x) / 2, (a.y + b.y) / 2, (pinch.k * Math.hypot(a.x - b.x, a.y - b.y)) / pinch.d / view.current.k);
        return;
      }
      if (drag) {
        if (Math.hypot(p.x - drag.sx, p.y - drag.sy) > 3) drag.moved = true;
        if (drag.node) {
          const w = toWorld(p.x, p.y);
          drag.node.fx = w.x;
          drag.node.fy = w.y;
        } else {
          view.current.x = drag.vx + p.x - drag.sx;
          view.current.y = drag.vy + p.y - drag.sy;
          draw.current();
        }
        return;
      }
      const h = pick(p.x, p.y);
      if (h !== hover.current) {
        hover.current = h;
        c.style.cursor = h ? "pointer" : "grab";
        draw.current();
      }
    };
    const up = (e: PointerEvent) => {
      pointers.delete(e.pointerId);
      if (pointers.size < 2) pinch = null;
      if (!drag) return;
      s.alphaTarget(0);
      if (!drag.moved) {
        // A click: open the node (and unpin it), or close on the background.
        if (drag.node) {
          drag.node.fx = null;
          drag.node.fy = null;
        }
        onSelect(drag.node ? drag.node.id : null);
      }
      drag = null;
    };
    const leave = () => {
      hover.current = null;
      draw.current();
    };
    const zoomAt = (px: number, py: number, factor: number) => {
      const v = view.current;
      const k = Math.min(4, Math.max(0.25, v.k * factor));
      v.x = px - ((px - v.x) * k) / v.k;
      v.y = py - ((py - v.y) * k) / v.k;
      v.k = k;
      draw.current();
    };
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const p = c.getBoundingClientRect();
      zoomAt(e.clientX - p.left, e.clientY - p.top, Math.exp(-e.deltaY * 0.0015));
    };
    c.addEventListener("pointerdown", down);
    c.addEventListener("pointermove", move);
    c.addEventListener("pointerup", up);
    c.addEventListener("pointercancel", up);
    c.addEventListener("pointerleave", leave);
    c.addEventListener("wheel", wheel, { passive: false });
    return () => {
      s.stop();
      ro.disconnect();
      c.removeEventListener("pointerdown", down);
      c.removeEventListener("pointermove", move);
      c.removeEventListener("pointerup", up);
      c.removeEventListener("pointercancel", up);
      c.removeEventListener("pointerleave", leave);
      c.removeEventListener("wheel", wheel);
    };
  }, [graph, onSelect]);

  // Centre on the node opened from the search or the panel.
  useEffect(() => {
    draw.current();
    const n = selected !== null ? graph.byId.get(selected) : null;
    const c = canvas.current;
    if (!n || !c || n.x === undefined) return;
    const r = c.getBoundingClientRect();
    const v = view.current;
    const target = { x: r.width / 2 - n.x * v.k, y: r.height / 2 - n.y! * v.k };
    const from = { x: v.x, y: v.y };
    const t0 = performance.now();
    let raf = 0;
    const step = (t: number) => {
      const a = Math.min(1, (t - t0) / 350);
      const e = 1 - Math.pow(1 - a, 3);
      v.x = from.x + (target.x - from.x) * e;
      v.y = from.y + (target.y - from.y) * e;
      draw.current();
      if (a < 1) raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [selected, graph]);

  return <canvas ref={canvas} className="network" />;
}

// ---- Side panel ---------------------------------------------------------------------------

function NodePanel({
  d,
  onOpen,
  onClose,
}: {
  d: Theme & { deadlines?: Theme["tasks"]; sensitive?: boolean };
  onOpen: (id: number) => void;
  onClose: () => void;
}) {
  const k = KIND[d.kind];
  const chips = (title: string, list: Theme["parents"]) =>
    list.length > 0 && (
      <div className="panel-block">
        <h4>{title}</h4>
        <div className="chips">
          {list.map((r) => (
            <button key={r.id} className="chip" onClick={() => onOpen(r.id)}>
              <span className="dot-kind" style={{ background: KIND[r.kind]?.color ?? SENSITIVE }} /> {r.name}
            </button>
          ))}
        </div>
      </div>
    );
  return (
    <div className="node-panel">
      <header>
        <span className="pill" style={{ background: k?.color, color: "#fff" }}>
          {k?.label ?? d.kind}
        </span>
        <span className="grow" />
        <button className="ghost" onClick={onClose} aria-label="Fermer">
          ✕
        </button>
      </header>
      <h2>{d.name}</h2>
      {d.summary && <p className="summary">{d.summary}</p>}
      {chips("Fait partie de", d.parents)}
      {chips("Contient", d.children)}
      {chips("Lié à", d.related)}
      {(d.deadlines?.length ?? 0) > 0 && (
        <div className="panel-block">
          <h4>Échéances</h4>
          {d.deadlines!.map((t) => (
            <div key={t.id} className="row-item">
              📅 <span className="grow">{t.title}</span> <span className="muted small">{day(t.due)}</span>
            </div>
          ))}
        </div>
      )}
      {d.tasks.length > 0 && (
        <div className="panel-block">
          <h4>Tâches ouvertes</h4>
          {d.tasks.map((t) => (
            <div key={t.id} className="row-item">
              ○ <span className="grow">{t.title}</span> <span className="muted small">{day(t.due)}</span>
            </div>
          ))}
        </div>
      )}
      {d.memories.length > 0 && (
        <div className="panel-block">
          <h4>Ce que je sais ({d.memories.length})</h4>
          {d.memories.map((m) => (
            <div key={m.id} className="memory-item">
              <div>{m.content}</div>
              <div className="meta">
                <span>{memKind(m.kind)}</span>
                {m.date && <span>{day(m.date)}</span>}
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function Overview({ data, onChange }: { data: GraphData | null; onChange: () => void }) {
  const [busy, setBusy] = useState(false);
  if (!data) return <div className="muted">Chargement…</div>;
  const recent = [...data.nodes]
    .filter((n) => n.last && !n.sensitive)
    .sort((a, b) => (b.last ?? "").localeCompare(a.last ?? ""))
    .slice(0, 6);
  const decide = async (id: number, accept: boolean) => {
    setBusy(true);
    try {
      await post(`graph/proposals/${id}/${accept ? "accept" : "reject"}`, {});
      onChange();
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="node-panel">
      <h2>Mémoire</h2>
      <p className="summary">
        {data.nodes.length} nœuds · {data.edges.length} liens. Clique sur un nœud pour voir ce que Second Brain en sait.
        Le contour signale des tâches ouvertes.
      </p>
      {recent.length > 0 && (
        <div className="panel-block">
          <h4>Récemment</h4>
          {recent.map((n) => (
            <div key={n.id} className="row-item">
              <span className="dot-kind" style={{ background: KIND[n.kind]?.color }} />
              <span className="grow">{n.name}</span>
              <span className="muted small">{day(n.last)}</span>
            </div>
          ))}
        </div>
      )}
      {data.proposals.length > 0 && (
        <div className="panel-block">
          <h4>Thèmes proposés ({data.proposals.length})</h4>
          {data.proposals.map((p) => (
            <div key={p.id} className="row-item">
              <span className="grow">
                {p.name}
                {p.parent && <span className="muted small"> · dans {p.parent}</span>}
              </span>
              <button disabled={busy} onClick={() => decide(p.id, true)}>
                Oui
              </button>
              <button disabled={busy} className="ghost" onClick={() => decide(p.id, false)}>
                Non
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

const norm = (s: string) => s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
const memKind = (k: string) =>
  ({ fact: "fait", decision: "décision", idea: "idée", event: "événement", preference: "préférence", knowledge: "savoir" })[
    k
  ] ?? k;
