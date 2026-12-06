import { useCallback, useEffect, useState } from "react";
import { ApiError, get, getToken, setToken } from "./api";
import { flush, pending } from "./queue";
import Agenda from "./views/Agenda";
import Capture from "./views/Capture";
import Mails from "./views/Mails";
import ReviewView from "./views/Review";
import Tasks from "./views/Tasks";

const TABS = [
  { id: "agenda", label: "Agenda", icon: "▦" },
  { id: "review", label: "À valider", icon: "✓" },
  { id: "mail", label: "Mails", icon: "✉" },
  { id: "tasks", label: "Tâches", icon: "☰" },
  { id: "capture", label: "Note", icon: "✎" },
] as const;
type Tab = (typeof TABS)[number]["id"];

const fromHash = (): Tab => {
  const h = location.hash.slice(1);
  return (TABS.find((t) => t.id === h)?.id ?? "agenda") as Tab;
};

export default function App() {
  const [tab, setTab] = useState<Tab>(fromHash);
  const [token, setTok] = useState(getToken());
  const [online, setOnline] = useState(true);
  const [waiting, setWaiting] = useState(0);
  const [toReview, setToReview] = useState(0);
  const [authError, setAuthError] = useState(false);

  useEffect(() => {
    const on = () => setTab(fromHash());
    window.addEventListener("hashchange", on);
    return () => window.removeEventListener("hashchange", on);
  }, []);

  // Server reachable? Send the waiting notes when it is.
  const check = useCallback(async () => {
    if (!getToken()) return;
    try {
      const r = await get<{ proposals: unknown[]; suggestions: unknown[]; doubts: unknown[]; alerts: unknown[] }>(
        "review",
      );
      setOnline(true);
      setAuthError(false);
      setToReview(r.proposals.length + r.suggestions.length + r.doubts.length + r.alerts.length);
      setWaiting(await flush(getToken()));
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) setAuthError(true);
      else setOnline(false);
      setWaiting((await pending()).filter((n) => !n.error).length);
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
    <div className="shell">
      <nav className="nav">
        <div className="brand">
          <span className="logo">◎</span> Second Brain
        </div>
        {TABS.map((t) => (
          <button key={t.id} className={tab === t.id ? "on" : ""} onClick={() => go(t.id)}>
            <span className="ico">{t.icon}</span>
            <span className="lbl">{t.label}</span>
            {t.id === "review" && toReview > 0 && <span className="badge">{toReview}</span>}
            {t.id === "capture" && waiting > 0 && <span className="badge warn">{waiting}</span>}
          </button>
        ))}
        <div className="status">
          <span className={online ? "dot ok" : "dot off"} /> {online ? "connecté" : "hors ligne"}
          <button className="link" onClick={() => setAuthError(true)}>
            jeton
          </button>
        </div>
      </nav>
      <main className="main">
        {!online && tab !== "capture" && (
          <div className="banner">Serveur injoignable (Mac en veille ?). Les notes restent en file d'attente.</div>
        )}
        {tab === "agenda" && <Agenda />}
        {tab === "review" && <ReviewView onChange={check} />}
        {tab === "mail" && <Mails />}
        {tab === "tasks" && <Tasks />}
        {tab === "capture" && <Capture online={online} onQueued={check} />}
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
          Colle le jeton <code>SB_API_TOKEN</code> du serveur. Il reste sur cet appareil.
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
