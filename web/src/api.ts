// Client of `sb serve` (/v1/). The token stays on this device (localStorage).

const KEY = "sb.token";
export const getToken = () => localStorage.getItem(KEY) ?? "";
export const setToken = (t: string) => localStorage.setItem(KEY, t.trim());

export class ApiError extends Error {
  constructor(
    message: string,
    public status: number,
  ) {
    super(message);
  }
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`/v1/${path}`, {
    method,
    headers: { Authorization: `Bearer ${getToken()}`, ...(body ? { "Content-Type": "application/json" } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(data.error ?? `Erreur ${res.status}`, res.status);
  return data as T;
}

export const get = <T>(path: string) => call<T>("GET", path);
export const post = <T>(path: string, body: unknown) => call<T>("POST", path, body);

export interface Job {
  id: string;
  kind: string;
  status: "queued" | "running" | "done" | "failed";
  result?: { messages?: string[]; [k: string]: unknown } | null;
  error?: string | null;
}

/** Queue a job and wait for its end (the server runs them one at a time). */
export async function job(kind: string, payload: Record<string, unknown> = {}): Promise<Job> {
  let j = await post<Job>("jobs", { request_id: crypto.randomUUID(), kind, payload });
  for (let wait = 400; j.status === "queued" || j.status === "running"; wait = Math.min(wait * 1.5, 3000)) {
    await new Promise((r) => setTimeout(r, wait));
    j = await get<Job>(`jobs/${j.id}`);
  }
  if (j.status === "failed") throw new ApiError(j.error ?? "Échec", 500);
  return j;
}

// ---- Shapes returned by the server ----

export interface WeekItem {
  id: string;
  type: "event" | "routine" | "session";
  title: string;
  calendar: string;
  kind: string;
  start: string;
  end: string;
  status?: string;
  task_id?: number;
}
export interface Week {
  from: string;
  days: number;
  timezone: string;
  items: WeekItem[];
  due: { id: number; title: string; due: string; kind: string }[];
  calendars: { name: string; kind: string; edit: boolean }[];
}
export interface Mail {
  id: number;
  account: string;
  direction: string;
  from: string;
  subject: string;
  received_at: string;
  status: string;
  summary: string | null;
  category: string | null;
  importance: string;
  alert: boolean;
  sensitive: boolean;
}
export interface Proposal {
  id: number;
  origin: string;
  op: string;
  title: string;
  calendar: string | null;
  start: string | null;
  end: string | null;
  note: string | null;
  mail_subject: string | null;
  text: string;
}
export interface Review {
  doubts: Mail[];
  suggestions: { id: number; text: string; mail_subject: string | null; mail_from: string | null }[];
  proposals: Proposal[];
  alerts: string[];
}
export interface Task {
  id: number;
  kind: string;
  title: string;
  status: string;
  priority: number | null;
  due: string | null;
  estimate_min: number | null;
  project: string | null;
  done_min: number;
  planned_min: number;
  version: string;
}
