import { serviceIcons } from "./serviceIcons";
import { useEffect, useState } from "react";
import { api, IpInfo, NetworkIpReport, ServiceResult } from "../api";
import { t } from "../i18n";
import { showToast } from "../toast";
import { Icon, IconName } from "./Icon";
import "./network.css";

const tr = (zh: string, en: string) => (document.documentElement.lang.startsWith("zh") ? zh : en);
const services = [
  "Google",
  "YouTube",
  "GitHub",
  "Cloudflare",
  "Antigravity",
  "Codex",
  "Claude",
  "Grok",
  "Tencent",
  "Alibaba",
  "Bilibili",
  "Kimi",
];
const providers = ["ipapi.is", "IPQuery", "proxycheck.io", "FreeIPAPI"];
const keys = ["proxy", "vpn", "tor", "dc", "abuse"] as const;
const labels = [tr("代理", "Proxy"), "VPN", "Tor", tr("机房", "IDC"), tr("滥用", "Abuse")];
const unknown = tr("未知", "Unknown");
const locationOf = (v?: IpInfo | null) =>
  [...new Set([v?.country, v?.region, v?.city, v?.isp].filter(Boolean))].join(" · ");
const latency = (ms?: number | null) => (ms == null ? "" : ms + " ms");
function Tile({
  label,
  value,
  detail,
  tag,
  icon,
  warn,
}: {
  label: string;
  value?: string | null;
  detail?: string;
  tag?: string;
  icon: IconName;
  warn?: boolean;
}) {
  return (
    <div className="ip-cell">
      <div>
        <Icon name={icon} size={16} />
        {label}
        <strong className={warn ? "caution" : "good"}>{tag}</strong>
      </div>
      <button
        type="button"
        title={value || unknown}
        disabled={!value}
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(value!);
            showToast(t("copied"), "info");
          } catch {
            showToast(tr("复制失败", "Copy failed"), "error");
          }
        }}
      >
        <b>{value || "—"}</b>
        {value && (
          <svg width="14" height="14" fill="none" stroke="currentColor" viewBox="0 0 16 16">
            <rect x="6" y="6" width="8" height="8" rx="2" />
            <path d="M4 10H2V2h8v2" />
          </svg>
        )}
      </button>
      <small title={detail}>{detail || unknown}</small>
    </div>
  );
}
type Check = ServiceResult | "pending" | "failed" | undefined;
const failed = (r: Check) => r === "failed" || (typeof r === "object" && r.status >= 400);
const slow = (r: Check) => typeof r === "object" && r.status < 400 && r.ms >= 1200;
export function NetworkPanel({
  settings,
  testing,
  onBusy,
}: {
  settings: () => void;
  testing: boolean;
  onBusy: (v: boolean) => void;
}) {
  const [report, setReport] = useState<NetworkIpReport | null>(null);
  const [checks, setChecks] = useState<Record<string, Check>>({});
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  async function probe(id: string) {
    setChecks((prev) => ({ ...prev, [id]: "pending" }));
    const result = await api.testService(id).catch(() => "failed" as const);
    setChecks((prev) => ({ ...prev, [id]: result }));
  }
  async function refresh() {
    setLoading(true);
    setError("");
    setReport(null);
    services.forEach((id) => void probe(id));
    try {
      setReport(await api.detectNetworkIp());
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }
  const results = Object.values(checks);
  const busy = loading || results.includes("pending");
  useEffect(() => onBusy(busy), [busy, onBusy]);
  const a = report?.active,
    d = report?.direct,
    p = report?.proxy,
    dns = report?.dns;
  const sources = report?.sources || [];
  const count = sources.filter(Boolean).length;
  const flags = keys.map((key) => {
    const hits = sources.filter((s) => s?.[key]).length;
    const known = sources.filter((s) => s?.[key] != null).length;
    return { hits, known };
  });
  const hits = flags.filter((f) => f.hits).length;
  const raw = sources.find((s) => s?.risk != null)?.risk;
  const registered = sources.find((s) => s?.registered)?.registered;
  const network = sources.find((s) => s?.network)?.network;
  const weights = [15, 10, 25, 10, 40];
  const coverage = flags.reduce((n, f, i) => n + (f.known ? weights[i] : 0), 0);
  const penalty = flags.reduce((n, f, i) => n + (f.hits ? weights[i] : 0), 0);
  const score = count >= 2 && coverage >= 50 ? Math.round(100 * (1 - penalty / coverage)) : null;
  const region = typeof checks.YouTube === "object" ? checks.YouTube.region : null;
  const compare = (code?: string | null) =>
    code && a?.country?.length === 2 && code.length === 2
      ? code === a.country
        ? tr("地区一致", "Match")
        : tr("地区不同", "Different")
      : "";
  const route = report
    ? t(
        report.proxy_mode === "custom"
          ? "proxyModeCustom"
          : report.proxy_mode === "direct"
            ? "proxyModeDirect"
            : "proxyModeSystem",
      )
    : "";
  const tested = report !== null || !!error;
  const state = loading
    ? tr("正在检测", "Checking")
    : !tested
      ? tr("网络环境检测", "Network diagnostics")
      : score == null
        ? tr("暂时无法评分", "Insufficient data")
        : tr("出口 IP 评分", "Exit IP score");
  return (
    <section className="network">
      <div className="net-summary">
        <div
          className="dial"
          style={{ background: "conic-gradient(var(--accent) " + (score ?? 0) + "%,var(--border) 0)" }}
        >
          <div>
            <b>{score ?? "—"}</b>/ 100
          </div>
        </div>
        <div className="net-copy">
          <h2>{state}</h2>
          <div>
            {error ||
              (loading
                ? t("netDiagIpDetecting")
                : !tested
                  ? tr(
                      "将直连国内站点、查询系统 DNS，并向下方数据源查询出口 IP。",
                      "Checks domestic sites directly, system DNS and exit IP via the providers below.",
                    )
                  : score == null
                    ? tr(
                        `可用数据源 ${count}/4，需至少 2 个且已知指标权重达到 50%。`,
                        `${count}/4 sources. Requires two and 50% weighted coverage.`,
                      )
                    : tr("根据已知风险标记估算，仅供参考。", "Estimated from known risk flags only."))}
          </div>
          <div className="net-facts">
            {compare(dns?.country) && <span>DNS {compare(dns?.country)}</span>}
            {region && <span>Google · {region}</span>}
            {a && d && (
              <span>
                {a.ip === d.ip ? tr("两地出口相同", "Same exit") : tr("两地出口不同", "Different exits")}
              </span>
            )}
          </div>
        </div>
        <button className="primary" disabled={busy || testing} onClick={refresh}>
          <Icon name="retry" size={15} />
          {busy ? tr("检测中", "Testing") : tested ? tr("重新检测", "Retest") : tr("开始检测", "Run tests")}
        </button>
      </div>
      <div className="ip-grid">
        <Tile
          icon="radar"
          label={tr("国内直连 IP", "Direct IP")}
          value={d?.ip}
          detail={[locationOf(d), d?.source].filter(Boolean).join(" · ")}
          tag={latency(d?.latency_ms)}
          warn={(d?.latency_ms ?? 0) >= 1200}
        />
        <Tile
          icon="external"
          label={tr("海外出口 IP", "Exit IP")}
          value={a?.ip}
          detail={[locationOf(a), a?.source].filter(Boolean).join(" · ")}
          tag={latency(a?.latency_ms)}
          warn={(a?.latency_ms ?? 0) >= 1200}
        />
        <Tile
          icon="software"
          label={tr("局域网 IP", "LAN IP")}
          value={report?.lan}
          detail={tr("本机路由 IPv4", "Local route IPv4")}
        />
        <Tile
          icon="grid"
          label="IPv6"
          value={report?.ipv6}
          detail={report?.ipv6 ? route : tr("未检测到 IPv6", "IPv6 not detected")}
          tag={report?.ipv6 ? tr("已检测到", "Detected") : ""}
        />
        <Tile
          icon="search"
          label={tr("系统 DNS 解析 IP", "System DNS IP")}
          value={dns?.ip}
          detail={[dns?.country, dns?.isp].filter(Boolean).join(" · ")}
          tag={compare(dns?.country)}
          warn={!!compare(dns?.country) && dns?.country !== a?.country}
        />
        <Tile
          icon="link"
          label={tr("应用代理", "App proxy")}
          value={p?.address}
          detail={[route, p?.protocol.toUpperCase()].filter(Boolean).join(" · ")}
          tag={p ? latency(p.ms) || tr("连接失败", "Failed") : ""}
          warn={p?.ms === null}
        />
      </div>
      <div className="net-section">
        <header>
          <h3>
            <Icon name="alert" size={17} />
            {tr("IP 类型与风险标记", "IP type and risk")}
          </h3>
          <button onClick={settings}>{t("netDiagOpenProxySettings")}</button>
        </header>
        <div className="net-types">
          <div>
            {tr("网络类型", "Network")}
            <b className={flags[3].hits ? "bad" : ""}>
              {flags[3].hits ? tr("数据中心（IDC）", "Data center") : network || unknown}
            </b>
          </div>
          <div>
            {tr("注册地与定位", "Registration / location")}
            <b>
              {registered || unknown} · {a?.country || unknown}
            </b>
          </div>
          <div>
            {tr("Google 识区（YouTube）", "Google region (YouTube)")}
            <b>{[region, compare(region)].filter(Boolean).join(" · ") || unknown}</b>
          </div>
        </div>
        <div className="risk-strip">
          <b>{coverage ? hits + "/5" : "—"}</b>
          {flags.map(({ hits, known }, i) => (
            <span key={i} className={hits ? "bad" : known ? "good" : ""}>
              {labels[i]} {known ? `${hits}/${known}` : "—"}
            </span>
          ))}
        </div>
        <details>
          <summary>
            {count}/4 {tr("个数据源可用 · 查看评分依据", "sources · Score details")}{" "}
            {raw != null && " · IPQuery " + raw + "/100"}
          </summary>
          {providers.map((name, i) => (
            <p key={name}>
              <b>{name}</b>　
              {sources[i]
                ? keys
                    .map(
                      (k, j) =>
                        labels[j] + " " + (sources[i]?.[k] == null ? "—" : sources[i]?.[k] ? "✓" : "×"),
                    )
                    .join("　")
                : "—"}
            </p>
          ))}
          {tr(
            "✓ 命中，× 未命中，— 未知。按上方顺序权重为 15、10、25、10、40。任一来源命中即扣分，按已知权重折算为百分制。IPQuery 风险值独立显示，越高风险越大。",
            "✓ flagged, × clear, — unknown. Weights 15/10/25/10/40. Any hit deducts its weight. Score normalized over known weights. Higher IPQuery risk is worse.",
          )}
        </details>
      </div>
      <div className="net-section services">
        <header>
          <h3>
            <Icon name="zap" size={17} />
            {tr("服务连通性", "Service connectivity")}
          </h3>
          <small>{tr("点击单独重测 · HTTP ≥ 1200 ms 标为较慢", "Click to retest · Slow ≥ 1200 ms")}</small>
          <span>
            {results.filter(failed).length} {tr("项未通过", "failed")} · {results.filter(slow).length}{" "}
            {tr("项较慢", "slow")}
          </span>
        </header>
        {[tr("海外常用", "Global"), tr("海外 AI", "AI"), tr("国内常用", "China")].map((group, i) => (
          <div className="svc-row" key={group}>
            <span>{group}</span>
            {services.slice(i * 4, i * 4 + 4).map((id, j) => {
              const path = serviceIcons[i * 4 + j];
              const r = checks[id],
                result = typeof r === "object" ? r : null;
              const name =
                i === 2
                  ? [tr("腾讯", "Tencent"), tr("阿里", "Alibaba"), tr("B 站", "Bilibili"), "Kimi"][j]
                  : id;
              return (
                <button
                  key={id}
                  className={failed(r) ? "bad" : slow(r) ? "caution" : result ? "good" : ""}
                  disabled={r === "pending" || testing}
                  onClick={() => probe(id)}
                  title={result ? "HTTP " + result.status + " · " + latency(result.ms) : name}
                >
                  <i aria-hidden="true">
                    {path ? (
                      <svg viewBox="0 0 24 24" width="22" height="22" fill="currentColor">
                        <path d={path} />
                      </svg>
                    ) : id === "Codex" ? (
                      "</>"
                    ) : id === "Grok" ? (
                      "G"
                    ) : (
                      "A"
                    )}
                  </i>
                  <b>{name}</b>
                  <em>
                    {result
                      ? failed(r)
                        ? "HTTP " + result.status
                        : latency(result.ms)
                      : r === "pending"
                        ? "…"
                        : r
                          ? tr("失败", "Failed")
                          : "—"}
                  </em>
                  <small>
                    {i === 2 || report?.proxy_mode === "direct"
                      ? tr("直连", "Direct")
                      : p
                        ? tr("代理", "Proxy")
                        : tr("默认", "Default")}
                  </small>
                  <u style={{ width: result ? Math.min(100, result.ms / 15) + "%" : 0 }} />
                </button>
              );
            })}
          </div>
        ))}
      </div>
    </section>
  );
}
