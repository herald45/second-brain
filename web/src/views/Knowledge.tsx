import { useEffect, useMemo, useState } from "react";
import { get, type KNode, type Knowledge, type Memory, type Theme } from "../api";
import { day } from "../time";

const KIND: Record<string, string> = {
  area: "Domaine",
  theme: "Thème",
  project: "Projet",
  goal: "Objectif",
  concept: "Notion",
  idea: "Idée",
};
const MEMORY: Record<string, string> = {
  profile: "Profil",
  knowledge: "Connaissance",
  decision: "Décision",
  episodic: "Vécu",
  idea: "Idée",
  goal: "Objectif",
  resource: "Ressource",
};
const EPI: Record<string, string> = { experience: "vécu", opinion: "avis", hypothesis: "hypothèse" };
const TREE_KINDS = ["area", "theme", "project", "goal"];

export default function KnowledgeView() {
  const [k, setK] = useState<Knowledge | null>(null);
  const [sel, setSel] = useState<number | null>(() => Number(new URLSearchParams(location.search).get("t")) || null);
  const [q, setQ] = useState("");
  const [err, setErr] = useState("");

  useEffect(() => {
    get<Knowledge>("knowledge")
      .then(setK)
      .catch((e) => setErr(e.message));
  }, []);

  const pick = (id: number | null) => {
    setSel(id);
    history.replaceState(null, "", id ? `?t=${id}${location.hash}` : `/${location.hash}`);
    window.scrollTo({ top: 0 });
  };

  if (err) return <div className="err">{err}</div>;
  if (!k) return <div className="muted">Chargement…</div>;
  return (
    <div className="kn">
      <aside className="tree">
        <input className="search" placeholder="Chercher un thème…" value={q} onChange={(e) => setQ(e.target.value)} />
        <button className={sel === null ? "tnode on" : "tnode"} onClick={() => pick(null)}>
          <span className="tname">Vue d'ensemble</span>
        </button>
        <Tree nodes={k.nodes} sel={sel} pick={pick} q={q} />
      </aside>
      <section className="pane">
        {sel === null ? <Overview k={k} pick={pick} /> : <ThemeView id={sel} pick={pick} nodes={k.nodes} />}
      </section>
    </div>
  );
}

function Tree({ nodes, sel, pick, q }: { nodes: KNode[]; sel: number | null; pick: (id: number) => void; q: string }) {
  const [open, setOpen] = useState<Set<number>>(new Set());
  const ids = useMemo(() => new Set(nodes.map((n) => n.id)), [nodes]);
  const kids = useMemo(() => {
    const m = new Map<number | null, KNode[]>();
    for (const n of nodes) {
      const p = n.parent !== null && ids.has(n.parent) ? n.parent : null;
      if (p === null && !TREE_KINDS.includes(n.kind)) continue; // loose notions: listed apart
      if (!m.has(p)) m.set(p, []);
      m.get(p)!.push(n);
    }
    for (const l of m.values()) l.sort((a, b) => b.total - a.total || a.name.localeCompare(b.name));
    return m;
  }, [nodes, ids]);
  const loose = nodes
    .filter((n) => !TREE_KINDS.includes(n.kind) && (n.parent === null || !ids.has(n.parent)) && n.total > 0)
    .sort((a, b) => b.total - a.total);

  const s = q.trim().toLowerCase();
  if (s) {
    const hits = nodes.filter((n) => n.name.toLowerCase().includes(s)).sort((a, b) => b.total - a.total);
    return (
      <div>
        {hits.map((n) => (
          <Row key={n.id} n={n} depth={0} sel={sel} pick={pick} />
        ))}
        {hits.length === 0 && <div className="muted small pad">Aucun thème.</div>}
      </div>
    );
  }

  const render = (parent: number | null, depth: number): React.ReactNode =>
    (kids.get(parent) ?? [])
      .filter((n) => n.total > 0 || (kids.get(n.id) ?? []).length > 0)
      .map((n) => {
        const has = (kids.get(n.id) ?? []).some((c) => c.total > 0);
        const isOpen = open.has(n.id) || depth === 0;
        return (
          <div key={n.id}>
            <Row
              n={n}
              depth={depth}
              sel={sel}
              pick={pick}
              toggle={
                has && depth > 0
                  ? () => {
                      const o = new Set(open);
                      if (o.has(n.id)) o.delete(n.id);
                      else o.add(n.id);
                      setOpen(o);
                    }
                  : undefined
              }
              isOpen={isOpen}
            />
            {has && isOpen && render(n.id, depth + 1)}
          </div>
        );
      });

  return (
    <div>
      {render(null, 0)}
      {loose.length > 0 && (
        <>
          <div className="tsec">Notions</div>
          {loose.map((n) => (
            <Row key={n.id} n={n} depth={0} sel={sel} pick={pick} />
          ))}
        </>
      )}
    </div>
  );
}

function Row(props: {
  n: KNode;
  depth: number;
  sel: number | null;
  pick: (id: number) => void;
  toggle?: () => void;
  isOpen?: boolean;
}) {
  const { n, depth, sel, pick, toggle, isOpen } = props;
  return (
    <div className={`tnode k-${n.kind} ${sel === n.id ? "on" : ""}`} style={{ paddingLeft: 8 + depth * 14 }}>
      {toggle ? (
        <button className="tw" onClick={toggle}>
          {isOpen ? "▾" : "▸"}
        </button>
      ) : (
        <span className="tw" />
      )}
      <button className="tname" onClick={() => pick(n.id)}>
        {n.name}
      </button>
      {n.total > 0 && <span className="tcount">{n.total}</span>}
    </div>
  );
}

function Overview({ k, pick }: { k: Knowledge; pick: (id: number) => void }) {
  const top = k.nodes
    .filter((n) => TREE_KINDS.includes(n.kind) && n.total > 0)
    .sort((a, b) => b.total - a.total)
    .slice(0, 9);
  return (
    <div>
      <header className="bar">
        <h2>Ce que je sais</h2>
        <span className="muted">
          {k.memories} souvenirs · {k.nodes.length} thèmes et notions
        </span>
      </header>
      <div className="cards">
        {top.map((n) => (
          <button key={n.id} className="tcard" onClick={() => pick(n.id)}>
            <span className={`kind k-${n.kind}`}>{KIND[n.kind] ?? n.kind}</span>
            <b>{n.name}</b>
            {n.summary && <span className="muted small clamp">{n.summary}</span>}
            <span className="muted small">
              {n.total} souvenir{n.total > 1 ? "s" : ""}
              {n.last ? ` · ${day(n.last)}` : ""}
              {n.open_tasks > 0 ? ` · ${n.open_tasks} tâche${n.open_tasks > 1 ? "s" : ""}` : ""}
            </span>
          </button>
        ))}
      </div>
      <h3 className="sec">Appris récemment</h3>
      <Memories list={k.recent} showEntities />
    </div>
  );
}

function ThemeView({ id, pick, nodes }: { id: number; pick: (id: number) => void; nodes: KNode[] }) {
  const [t, setT] = useState<Theme | null>(null);
  const [kind, setKind] = useState("");
  const [err, setErr] = useState("");
  useEffect(() => {
    setT(null);
    setKind("");
    get<Theme>(`knowledge?entity=${id}`)
      .then(setT)
      .catch((e) => setErr(e.message));
  }, [id]);
  if (err) return <div className="err">{err}</div>;
  if (!t) return <div className="muted">Chargement…</div>;
  const counts = t.memories.reduce<Record<string, number>>((m, x) => ({ ...m, [x.kind]: (m[x.kind] ?? 0) + 1 }), {});
  const shown = kind ? t.memories.filter((m) => m.kind === kind) : t.memories;
  const known = new Set(nodes.map((n) => n.id));
  const chip = (r: { id: number; name: string; kind: string }) => (
    <button key={r.id} className={`chip k-${r.kind}`} disabled={!known.has(r.id)} onClick={() => pick(r.id)}>
      {r.name}
    </button>
  );
  return (
    <div>
      {t.parents.length > 0 && <div className="crumbs">{t.parents.map(chip)}</div>}
      <header className="bar">
        <h2>{t.name}</h2>
        <span className={`kind k-${t.kind}`}>{KIND[t.kind] ?? t.kind}</span>
      </header>
      {t.summary && <p className="summary">{t.summary}</p>}

      {t.tasks.length > 0 && (
        <div className="card">
          <h3>Tâches ouvertes</h3>
          {t.tasks.map((x) => (
            <div key={x.id} className="line">
              {x.due && <span className="date">{day(x.due)}</span>}
              {x.title}
            </div>
          ))}
        </div>
      )}
      {t.children.length > 0 && (
        <div className="links">
          <span className="muted small">Contient</span> {t.children.map(chip)}
        </div>
      )}
      {t.related.length > 0 && (
        <div className="links">
          <span className="muted small">Lié à</span> {t.related.map(chip)}
        </div>
      )}

      <div className="filters">
        <button className={kind === "" ? "chip on" : "chip"} onClick={() => setKind("")}>
          Tout ({t.memories.length})
        </button>
        {Object.entries(counts)
          .sort((a, b) => b[1] - a[1])
          .map(([k2, n]) => (
            <button key={k2} className={kind === k2 ? "chip on" : "chip"} onClick={() => setKind(k2)}>
              {MEMORY[k2] ?? k2} ({n})
            </button>
          ))}
      </div>
      <Memories list={shown} />
      {t.memories.length === 0 && <div className="muted">Rien d'enregistré pour l'instant.</div>}
    </div>
  );
}

function Memories({ list, showEntities }: { list: Memory[]; showEntities?: boolean }) {
  return (
    <div className="mems">
      {list.map((m) => (
        <div key={m.id} className={`mem m-${m.kind}`}>
          <div className="mtop">
            <span className="mkind">{MEMORY[m.kind] ?? m.kind}</span>
            {m.epistemic && m.epistemic !== "fact" && (
              <span className="muted small">({EPI[m.epistemic] ?? m.epistemic})</span>
            )}
            <span className="grow" />
            <span className="muted small">{day(m.date)}</span>
          </div>
          <div>{m.content}</div>
          {showEntities && m.entities && <div className="muted small">{m.entities}</div>}
        </div>
      ))}
    </div>
  );
}
