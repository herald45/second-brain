// Dates shown in the server's time zone (Europe/Paris), whatever the device's.

let zone = "Europe/Paris";
export const setZone = (z: string) => (zone = z || zone);

const fmt = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat("fr-FR", { timeZone: zone, ...o });

export const hm = (iso: string) => fmt({ hour: "2-digit", minute: "2-digit" }).format(new Date(iso));
export const dayLabel = (iso: string) =>
  fmt({ weekday: "long", day: "numeric", month: "long" }).format(new Date(iso));
export const shortDay = (iso: string) => fmt({ weekday: "short", day: "numeric" }).format(new Date(iso));
/** YYYY-MM-DD of an instant in the zone. */
export const dayKey = (iso: string | Date) => fmt({ year: "numeric", month: "2-digit", day: "2-digit" })
  .format(new Date(iso))
  .split("/")
  .reverse()
  .join("-");
/** Minutes since local midnight. */
export function minutes(iso: string): number {
  const [h, m] = hm(iso).split(":").map(Number);
  return h * 60 + m;
}
export function ago(iso: string): string {
  const d = new Date(iso);
  const today = dayKey(new Date());
  if (dayKey(d) === today) return hm(iso);
  return fmt({ day: "numeric", month: "short" }).format(d);
}
/** Noon of day `key` + n days, as an ISO string (safe across DST). */
export function addDays(key: string, n: number): string {
  const d = new Date(`${key}T12:00:00Z`);
  d.setUTCDate(d.getUTCDate() + n);
  return d.toISOString().slice(0, 10);
}
