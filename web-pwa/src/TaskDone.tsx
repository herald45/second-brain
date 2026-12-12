import { useState } from "react";
import { job } from "./api";

/** "Fait" / "Plus d'actualité" on a deadline or a milestone task: done or cancelled
 *  (logged, `sb undo` puts it back). */
export default function TaskDone({ id, version, onDone }: { id: number; version: string; onDone: () => void }) {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const set = async (status: "done" | "cancelled") => {
    setBusy(true);
    setErr("");
    try {
      await job("task_status", { id, version, status });
      onDone();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "échec");
    } finally {
      setBusy(false);
    }
  };
  return (
    <span className="task-done">
      <button className="mini" disabled={busy} onClick={() => set("done")} title="C'est fait">
        ✓ Fait
      </button>
      <button className="mini ghost" disabled={busy} onClick={() => set("cancelled")} title="Plus d'actualité">
        Plus d'actualité
      </button>
      {err && <span className="err small">{err}</span>}
    </span>
  );
}
