// Dates shown in French, in the server's zone (Europe/Paris).

const zone = "Europe/Paris";
const fmt = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat("fr-FR", { timeZone: zone, ...o });

/** "12 déc." from a date or a timestamp; "aujourd'hui", "demain" when near. */
export function day(s: string | null): string {
  if (!s) return "";
  const d = new Date(s.length === 10 ? `${s}T12:00:00Z` : s);
  const key = (x: Date) => fmt({ year: "numeric", month: "2-digit", day: "2-digit" }).format(x);
  const now = new Date();
  if (key(d) === key(now)) return "aujourd'hui";
  if (key(d) === key(new Date(now.getTime() + 86_400_000))) return "demain";
  const sameYear = fmt({ year: "numeric" }).format(d) === fmt({ year: "numeric" }).format(now);
  return fmt({ weekday: "short", day: "numeric", month: "short", ...(sameYear ? {} : { year: "numeric" }) }).format(d);
}
