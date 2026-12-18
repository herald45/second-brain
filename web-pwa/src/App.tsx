import { useCallback, useEffect, useState } from "react";
import { ApiError, get, getToken, job, setToken } from "./api";
import { flush, pending } from "./queue";
import { flushAdds, pendingAdds } from "./padQueue";
import GoalsView from "./views/Goals";
import PadView from "./views/Pad";
import MemoryView from "./views/Memory";

const TABS = [
  { id: "pad", label: "Bloc-notes", icon: "✎" },
  { id: "goals", label: "Objectifs", icon: "◎" },
  { id: "memory", label: "Mémoire", icon: "✳" },
] as const;
type Tab = (typeof TABS)[number]["id"];

const fromHash = (): Tab => TABS.find((t) => t.id === location.hash.slice(1))?.id ?? "pad";

export default function App() {
  const [tab, setTab] = useState<Tab>(fromHash);
  const [token, setTok] = useState(getToken());
  const [online, setOnline] = useState(true);
  const [waiting, setWaiting] = useState(0);
  const [authError, setAuthError] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshMsg, setRefreshMsg] = useState("");

  // Pull the private vault and read it again, without the model.
  const refreshVault = async () => {
    setRefreshing(true);
    setRefreshMsg("");
    try {
      const r = await job("vault_refresh", {});
      const res = r.result ?? {};
      setRefreshMsg(
        `${res.files_changed ?? 0} fichier(s) relu(s) · ${res.tasks_created ?? 0} tâche(s) créée(s)` +
          ((res.messages as string[] | undefined)?.length ? ` · ${(res.messages as string[]).join(" · ")}` : ""),
      );
      window.dispatchEvent(new Event("sb-refresh"));
      check();
    } catch (e) {
      setRefreshMsg(e instanceof Error ? e.message : "échec");
    } finally {
      setRefreshing(false);
    }
  };

  useEffect(() => {
    const on = () => setTab(fromHash());
    window.addEventListener("hashchange", on);
    return () => window.removeEventListener("hashchange", on);
  }, []);

  // Server reachable? Send what waits on the device when it is.
  const check = useCallback(async () => {
    if (!getToken()) return;
    try {
      await get("health");
      setOnline(true);
      setAuthError(false);
      setWaiting((await flush(getToken())) + (await flushAdds(getToken())));
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) setAuthError(true);
      else setOnline(false);
      setWaiting(
        (await pending()).filter((n) => !n.error).length + (await pendingAdds()).filter((a) => !a.error).length,
      );
    }
  }, []);

  useEffect(() => {
    check();
    const t = setInterval(check, 60_000);
    window.addEventListener("online", check);
    document.addEventListener("visibilitychange", check);
    return () => {
      clearInterval(t);
      window.removeEventListener("online", check);
      document.removeEventListener("visibilitychange", check);
    };
  }, [check, token]);

  if (!token || authError) {
    return (
      <Login
        error={authError}
        onSave={(t) => {
          setToken(t);
          setTok(t);
          setAuthError(false);
        }}
      />
    );
  }

  const go = (t: Tab) => {
    location.hash = t;
    setTab(t);
  };

  return (
    <div className={`shell ${tab === "memory" ? "wide" : ""}`}>
      <nav className="nav">
        <div className="brand">
          <span className="logo">◎</span>
          <span className="lbl">Second Brain</span>
        </div>
        {TABS.map((t) => (
          <button
            key={t.id}
            className={`tab ${tab === t.id ? "on" : ""}`}
            onClick={() => go(t.id)}
          >
            <span className="ico">{t.icon}</span>
            <span className="lbl">{t.label}</span>
            {t.id === "pad" && waiting > 0 && <span className="badge warn">{waiting}</span>}
          </button>
        ))}
        <button className="tab refresh" onClick={refreshVault} disabled={refreshing || !online} title="Récupère le vault privé et relit tout, sans appel au modèle">
          <span className="ico">{refreshing ? "…" : "⇣"}</span>
          <span className="lbl">Actualiser le vault</span>
        </button>
        {refreshMsg && <div className="refresh-msg lbl">{refreshMsg}</div>}
        <div className="status">
          <span className={online ? "dot ok" : "dot off"} />
          <span className="lbl">{online ? "connecté" : "hors ligne"}</span>
          <button className="link lbl" onClick={() => setAuthError(true)}>
            jeton
          </button>
        </div>
      </nav>
      <main className="main">
        {!online && tab !== "pad" && (
          <div className="banner">Serveur injoignable (Mac en veille ?). Les notes restent sur l'appareil en attendant.</div>
        )}
        {tab === "goals" && <GoalsView />}
        {tab === "pad" && <PadView online={online} onQueued={check} />}
        {tab === "memory" && <MemoryView />}
      </main>
    </div>
  );
}

function Login({ onSave, error }: { onSave: (t: string) => void; error: boolean }) {
  const [v, setV] = useState("");
  return (
    <div className="login">
      <form
        className="card"
        onSubmit={(e) => {
          e.preventDefault();
          if (v.trim().length >= 24) onSave(v);
        }}
      >
        <h1>
          <span className="logo">◎</span> Second Brain
        </h1>
        <p className="muted">
          Colle le jeton du serveur (<code>data/secrets/api_token</code>). Il reste sur cet appareil.
        </p>
        {error && <p className="err">Jeton refusé.</p>}
        <input
          type="password"
          autoComplete="current-password"
          value={v}
          onChange={(e) => setV(e.target.value)}
          placeholder="jeton (24 caractères ou plus)"
        />
        <button className="primary" disabled={v.trim().length < 24}>
          Se connecter
        </button>
      </form>
    </div>
  );
}
