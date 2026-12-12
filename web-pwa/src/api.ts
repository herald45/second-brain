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
export const put = <T>(path: string, body: unknown) => call<T>("PUT", path, body);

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

export interface GNode {
  id: number;
  name: string;
  kind: string;
  parent: number | null;
  count: number;
  open_tasks: number;
  last: string | null;
  sensitive: boolean;
  declared: boolean;
}
export interface GraphData {
  nodes: GNode[];
  edges: { source: number; target: number; kind: "part_of" | "related"; why: string | null }[];
  proposals: { id: number; name: string; parent: string | null; seen: number; created_at: string }[];
  themes_declared: boolean;
}
export interface Pad {
  path: string;
  content: string;
  revision: string;
  unprocessed_chars: number;
}

export interface KNode {
  id: number;
  name: string;
  kind: string;
  summary: string | null;
  parent: number | null;
  count: number;
  total: number;
  last: string | null;
  open_tasks: number;
}
export interface Memory {
  id: number;
  kind: string;
  content: string;
  epistemic: string | null;
  date: string | null;
  entities: string | null;
}
export interface Knowledge {
  nodes: KNode[];
  memories: number;
  recent: Memory[];
}
export interface Ref {
  id: number;
  name: string;
  kind: string;
}
export interface Theme {
  id: number;
  name: string;
  kind: string;
  summary: string | null;
  parents: Ref[];
  children: Ref[];
  related: Ref[];
  tasks: { id: number; title: string; due: string | null }[];
  memories: Memory[];
}
// ---- Routines and goals (/v1/today, /v1/evening, /v1/objectives) ----

export interface Important {
  kind: string;
  start: string | null;
  end: string | null;
  title: string;
  place: string | null;
  task: number | null;
  notes: string[];
}
export interface AgendaEntry {
  start: string | null;
  end: string | null;
  title: string;
  place: string | null;
  kind: "event" | "session" | "routine";
  status: string | null;
}
export interface DueTask {
  id: number;
  title: string;
  kind: "task" | "deadline";
  project: string | null;
  due: string | null;
  due_label: string | null;
  rel: string | null;
  late: boolean;
  version: string;
}
export interface MailAction {
  category: string;
  action: string;
  due: string | null;
}
export interface MailSummary {
  alerts: string[];
  due: MailAction[];
  requests: MailAction[];
  counts: [string, number][];
  total: number;
  doubts: number;
  suggestions: number;
}
export interface Today {
  date: string;
  label: string;
  important: Important[];
  note: string | null;
  agenda: AgendaEntry[];
  deadlines: DueTask[];
  mail: MailSummary;
  messages: Message[];
}
export interface Message {
  id: number;
  channel: "mail" | "slack" | "teams" | "linkedin" | "autre";
  to: string | null;
  subject: string | null;
  text: string;
  status: "shown" | "waiting";
  account: string | null;
}
export interface PlanItem {
  key: string;
  group: "revision" | "session" | "routine" | "cancel";
  text: string;
}
export interface LinkedinDraft {
  kind: "reply" | "followup";
  reason: "event" | "silence" | "anniversary" | null;
  detail: string | null;
  id: number;
  peer: string;
  company: string;
  body: string;
  link: string;
}
export interface Evening {
  date: string;
  label: string;
  plan: { items: PlanItem[]; info: string[] };
  proposals: { id: number; origin: string; text: string }[];
  suggestions: { id: number; kind: string; title: string; date: string | null; mail_subject: string }[];
  proposed: DueTask[];
  drafts: { account: string; subject: string; by_app: boolean }[];
  messages: Message[];
  linkedin: LinkedinDraft[];
  recap: boolean;
  synthesis: string | null;
  auto: { streak: number; after: number; mode: string };
  pad_waiting: number;
}
export interface Milestone {
  title: string;
  status: "open" | "done" | "cancelled" | "proposed";
  task: number | null;
  version: string | null;
  due: string | null;
  due_label: string | null;
  rel: string | null;
  late: boolean;
}
export interface Goal {
  file: string;
  name: string;
  project: string | null;
  due: string | null;
  due_label: string | null;
  rel: string | null;
  written_due: string | null;
  done: number;
  total: number;
  milestones: Milestone[];
}

export interface Suggestion {
  id: number;
  kind: "task" | "event" | "other";
  title: string;
  date: string | null;
  project: string | null;
  mail_subject: string | null;
  mail_from: string | null;
}
export interface Review {
  suggestions: Suggestion[];
}
