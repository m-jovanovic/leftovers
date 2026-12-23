// Turning numbers into words. English only, with fixed month names, so a
// label always has the same shape whatever the system locale is.

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const YEAR = 365 * DAY;

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

export function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** The written half of a status label: "now", "12 min", "3 h", "9 d", "2 y". */
export function shortAge(at: number, now: number): string {
  const ms = Math.max(0, now - at);
  if (ms < MINUTE) return "now";
  if (ms < HOUR) return `${Math.floor(ms / MINUTE)} min`;
  if (ms < DAY) return `${Math.floor(ms / HOUR)} h`;
  if (ms < YEAR) return `${Math.floor(ms / DAY)} d`;
  return `${Math.floor(ms / YEAR)} y`;
}

export function longAge(at: number, now: number): string {
  const ms = Math.max(0, now - at);
  if (ms < MINUTE) return "less than a minute";
  if (ms < HOUR) return plural(Math.floor(ms / MINUTE), "minute");
  if (ms < DAY) return plural(Math.floor(ms / HOUR), "hour");
  if (ms < YEAR) return plural(Math.floor(ms / DAY), "day");
  return plural(Math.floor(ms / YEAR), "year");
}

export function timeAgo(at: number, now: number): string {
  return now - at < MINUTE ? "just now" : `${longAge(at, now)} ago`;
}

/** The date on a status label: "Today", "14 Dec", or "Mar 2024" once a day no longer helps. */
export function shortDate(at: number, now: number): string {
  const date = new Date(at);
  if (date.toDateString() === new Date(now).toDateString()) return "Today";
  const month = MONTHS[date.getMonth()];
  return now - at < YEAR ? `${date.getDate()} ${month}` : `${month} ${date.getFullYear()}`;
}

export function fullDate(at: number): string {
  const date = new Date(at);
  const minutes = String(date.getMinutes()).padStart(2, "0");
  const hours = String(date.getHours()).padStart(2, "0");
  return `${date.getDate()} ${MONTHS[date.getMonth()]} ${date.getFullYear()}, ${hours}:${minutes}`;
}

export function formatBytes(bytes: number): string {
  const mb = bytes / 1024 ** 2;
  if (mb < 1) return "under 1 MB";
  if (mb < 1000) return `${Math.round(mb)} MB`;
  const gb = mb / 1024;
  return `${gb < 10 ? gb.toFixed(1) : Math.round(gb)} GB`;
}

export function formatHours(hours: number): string {
  if (hours >= 168 && hours % 168 === 0) return plural(hours / 168, "week");
  if (hours >= 24 && hours % 24 === 0) return plural(hours / 24, "day");
  return plural(hours, "hour");
}

/** "/Users/sam/code" to "~/code". For display only; copying always uses the full path. */
export function shortPath(path: string): string {
  return path.replace(/^(\/(?:home|Users)\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)(?=[/\\]|$)/, "~");
}

export function joinWords(words: string[]): string {
  if (words.length < 2) return words.join("");
  return `${words.slice(0, -1).join(", ")} and ${words[words.length - 1]}`;
}
