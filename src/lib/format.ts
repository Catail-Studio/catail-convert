// Numbers for people: file sizes and how much a conversion saved.

const UNITS = ["B", "KB", "MB", "GB", "TB"];

export function formatBytes(bytes: number, locale = "tr"): string {
  let unit = 0;
  let value = Math.abs(bytes);
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit++;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  const text = new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(value);
  return `${bytes < 0 ? "−" : ""}${text} ${UNITS[unit]}`;
}

/** "−83%" when the result is smaller, "+12%" when it grew; null without a before size. */
export function changePercent(before: number, after: number): string | null {
  if (before <= 0) return null;
  const pct = Math.round(((after - before) / before) * 100);
  if (pct === 0) return "0%";
  return pct < 0 ? `−${Math.abs(pct)}%` : `+${pct}%`;
}

/** "photo.jpg" → "photo", "logs.tar.gz" → "logs". */
export function stemOf(path: string): string {
  const name = fileName(path);
  const lower = name.toLowerCase();
  for (const suffix of [".tar.gz", ".tgz"]) {
    if (lower.endsWith(suffix)) return name.slice(0, -suffix.length);
  }
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}

export function dirOf(path: string): string {
  const cut = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return cut > 0 ? path.slice(0, cut) : path;
}

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}
