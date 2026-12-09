import { useCallback, useEffect, useState } from "react";
import { get } from "./api";

/** GET a route. `keep` says what of the answer may stay on this device to show offline
 *  (null: nothing is kept). Alerts of watched senders are never kept. */
export function useLoad<T>(route: string, keep: ((d: T) => T) | null = (d) => d) {
  const key = `sb.cache.${route}`;
  const [data, setData] = useState<T | null>(() => {
    const c = keep ? localStorage.getItem(key) : null;
    return c ? (JSON.parse(c) as T) : null;
  });
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [stale, setStale] = useState(false);

  const reload = useCallback(async () => {
    setLoading(true);
    try {
      const d = await get<T>(route);
      setData(d);
      setError("");
      setStale(false);
      if (keep) localStorage.setItem(key, JSON.stringify(keep(d)));
      else localStorage.removeItem(key);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Erreur");
      setStale(true);
    } finally {
      setLoading(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [route, key]);

  useEffect(() => {
    reload();
    // "Actualiser depuis le vault" (App) asks every view to read again.
    window.addEventListener("sb-refresh", reload);
    return () => window.removeEventListener("sb-refresh", reload);
  }, [reload]);

  return { data, error, loading, stale, reload };
}
