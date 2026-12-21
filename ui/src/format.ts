import { t } from "./i18n";

export function fmtBytes(n: number): string {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = n;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v.toFixed(i ? 1 : 0)} ${u[i]}`;
}

export function fmtRemaining(seconds: number): string {
  const minutes = Math.max(1, Math.ceil(seconds / 60));
  if (seconds < 60) return `${Math.max(1, Math.ceil(seconds))} ${t("secondsShort")}`;
  if (minutes < 60) return `${minutes} ${t("minutesShort")}`;
  return `${Math.floor(minutes / 60)} ${t("hoursShort")} ${minutes % 60} ${t("minutesShort")}`;
}
