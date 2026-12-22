use reqwest::Client;
use serde_json::{json, Value};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant},
};
use tokio::net::{TcpStream, UdpSocket};

const TIME: Duration = Duration::from_secs(5);

async fn body(mut response: reqwest::Response, limit: usize) -> Option<String> {
    let mut data = Vec::new();
    while data.len() < limit {
        let Some(chunk) = response.chunk().await.ok()? else {
            break;
        };
        data.extend_from_slice(&chunk[..chunk.len().min(limit - data.len())]);
    }
    Some(String::from_utf8_lossy(&data).into_owned())
}
async fn get(c: &Client, url: &str) -> Option<String> {
    let r = c
        .get(url)
        .timeout(TIME)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    body(r, 65536).await
}
async fn json_get(c: &Client, url: &str) -> Value {
    get(c, url)
        .await
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn flag(v: &Value) -> Option<bool> {
    match v.as_str() {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ => v.as_bool(),
    }
}
fn risk(i: usize, data: Value, ip: &str) -> Value {
    let d = &data;
    let (address, proxy, vpn, tor, dc, abuse, score, network, registered) = match i {
        0 => (
            d["ip"].as_str(),
            flag(&d["is_proxy"]),
            flag(&d["is_vpn"]),
            flag(&d["is_tor"]),
            flag(&d["is_datacenter"]),
            flag(&d["is_abuser"]),
            None,
            d["company"]["type"].as_str(),
            d["asn"]["country"].as_str(),
        ),
        1 => {
            let r = &d["risk"];
            (
                d["ip"].as_str(),
                flag(&r["is_proxy"]),
                flag(&r["is_vpn"]),
                flag(&r["is_tor"]),
                flag(&r["is_datacenter"]),
                None,
                r["risk_score"].as_u64().filter(|s| *s <= 100),
                None,
                None,
            )
        }
        2 => {
            let r = &d[ip];
            let kind = r["type"].as_str();
            (
                r.as_object().map(|_| ip),
                flag(&r["proxy"]),
                kind.filter(|x| *x == "VPN").map(|_| true),
                kind.filter(|x| *x == "TOR").map(|_| true),
                None,
                None,
                None,
                kind,
                None,
            )
        }
        _ => (
            d["ipAddress"].as_str(),
            flag(&d["isProxy"]),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        ),
    };
    if address.and_then(|s| s.parse::<IpAddr>().ok()) != ip.parse().ok()
        || [proxy, vpn, tor, dc, abuse].iter().all(Option::is_none) && score.is_none()
    {
        return Value::Null;
    }
    json!({"proxy":proxy,"vpn":vpn,"tor":tor,"dc":dc,"abuse":abuse,"risk":score,"network":network,"registered":registered})
}
async fn risks(c: &Client, ip: &str) -> Value {
    let Ok(ip) = ip.parse::<IpAddr>() else {
        return Value::Null;
    };
    let ip = ip.to_string();
    let urls = [
        format!("https://api.ipapi.is/?q={ip}"),
        format!("https://api.ipquery.io/{ip}"),
        format!("https://proxycheck.io/v2/{ip}?vpn=1"),
        format!("https://free.freeipapi.com/api/json/{ip}"),
    ];
    let (a, b, d, e) = tokio::join!(
        json_get(c, &urls[0]),
        json_get(c, &urls[1]),
        json_get(c, &urls[2]),
        json_get(c, &urls[3])
    );
    Value::Array(
        [a, b, d, e]
            .into_iter()
            .enumerate()
            .map(|(i, v)| risk(i, v, &ip))
            .collect(),
    )
}
async fn dns(c: &Client) -> Option<Value> {
    let addr = tokio::net::lookup_host(("whoami.akamai.net", 0))
        .await
        .ok()?
        .find(|a| a.is_ipv4())?
        .ip();
    if let IpAddr::V4(ip) = addr {
        if ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_unspecified()
            || matches!(ip.octets(), [198, 18 | 19, _, _])
        {
            return None;
        }
    }
    let geo = json_get(c, &format!("https://api.ip.sb/geoip/{addr}")).await;
    Some(json!({"ip":addr,"country":geo["country_code"],"isp":geo["organization"]}))
}
async fn local() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    socket.connect("1.1.1.1:53").await.ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(v) => Some(v),
        _ => None,
    }
}
async fn proxy_info(proxy: Option<&str>) -> Option<Value> {
    let url = url::Url::parse(proxy?).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']);
    let port = url.port_or_known_default()?;
    let address = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let start = Instant::now();
    let ms = tokio::time::timeout(Duration::from_secs(2), TcpStream::connect((host, port)))
        .await
        .ok()
        .and_then(Result::ok)
        .map(|_| start.elapsed().as_millis());
    Some(json!({"address":address,"protocol":url.scheme(),"ms":ms}))
}
pub async fn report(proxy: Option<&str>, display: Option<&str>) -> Result<Value, String> {
    let c = crate::build_client(proxy).map_err(|_| "Invalid proxy settings")?;
    let active = async {
        let active = crate::diag::detect_with(proxy, false).await.ok();
        let signals = match &active {
            Some(v) => risks(&c, &v.ip).await,
            None => Value::Null,
        };
        (active, signals)
    };
    let direct = async {
        let client = crate::build_client(Some(crate::DIRECT_PROXY)).ok()?;
        let start = Instant::now();
        let d = json_get(&client, "https://myip.ipip.net/json").await;
        if let Some(v) = crate::diag::parse_ipip_json(&d, start.elapsed().as_millis() as u64) {
            return Some(v);
        }
        None
    };
    let ((ip, sources), direct, lan, v6, resolver, proxy) = tokio::join!(
        active,
        direct,
        local(),
        get(&c, "https://api6.ipify.org"),
        tokio::time::timeout(TIME, dns(&c)),
        proxy_info(display)
    );
    let ipv6 = v6.and_then(|v| v.trim().parse::<Ipv6Addr>().ok());
    Ok(
        json!({"active":ip,"direct":direct,"lan":lan,"ipv6":ipv6,"dns":resolver.ok().flatten(),"proxy":proxy,"sources":sources}),
    )
}
fn youtube_region(text: &str) -> Option<&str> {
    ["\"GL\"", "\"INNERTUBE_CONTEXT_GL\"", "\"gl\""]
        .iter()
        .find_map(|key| {
            let code = text
                .split_once(key)?
                .1
                .trim_start()
                .strip_prefix(':')?
                .trim_start()
                .strip_prefix('"')?
                .split_once('"')?
                .0;
            (code.len() == 2 && code.bytes().all(|x| x.is_ascii_uppercase())).then_some(code)
        })
}
pub async fn service(id: &str, proxy: Option<&str>) -> Result<Value, String> {
    let (url, direct) = match id {
        "Google" => ("https://www.google.com/generate_204", false),
        "YouTube" => ("https://www.youtube.com/", false),
        "GitHub" => ("https://github.com/", false),
        "Cloudflare" => ("https://www.cloudflare.com/cdn-cgi/trace", false),
        "Antigravity" => ("https://antigravity.google/", false),
        "Codex" => ("https://chatgpt.com/codex", false),
        "Claude" => ("https://claude.ai/", false),
        "Grok" => ("https://grok.com/", false),
        "Tencent" => ("https://www.qq.com/", true),
        "Alibaba" => ("https://www.aliyun.com/", true),
        "Bilibili" => ("https://www.bilibili.com/", true),
        "Kimi" => ("https://www.kimi.com/", true),
        _ => return Err("Unknown service".into()),
    };
    let route = if direct {
        Some(crate::DIRECT_PROXY)
    } else {
        proxy
    };
    let c = crate::build_client(route).map_err(|_| "Invalid proxy")?;
    let start = Instant::now();
    let r = c.get(url).timeout(TIME).send().await.map_err(|e| {
        if e.is_timeout() {
            "Timeout"
        } else {
            "Connection failed"
        }
    })?;
    let ms = start.elapsed().as_millis();
    let status = r.status().as_u16();
    let page = if id == "YouTube" && status == 200 {
        body(r, 256 * 1024).await
    } else {
        None
    };
    Ok(json!({"ms":ms,"status":status,"region":page.as_deref().and_then(youtube_region)}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sources_are_bound_to_exit() {
        let data = json!({"ip":"1.1.1.1","is_vpn":false,"is_datacenter":true});
        assert!(risk(0, data.clone(), "8.8.8.8").is_null());
        let v = risk(0, data, "1.1.1.1");
        assert!(v["tor"].is_null());
        assert_eq!(v["dc"], true);
        assert_eq!(v["vpn"], false);
        assert!(risk(1, json!({"ip":"1.1.1.1"}), "1.1.1.1").is_null());
    }
    #[test]
    fn region_is_not_guessed() {
        assert_eq!(youtube_region(r#"{"GL":"US"}"#), Some("US"));
        assert_eq!(youtube_region(r#"{"gl":"unknown"}"#), None);
    }
    #[tokio::test]
    async fn restrict_targets_and_redact() {
        assert!(service("https://localhost", None).await.is_err());
        let p = proxy_info(Some("http://user:secret@127.0.0.1:1"))
            .await
            .unwrap();
        assert_eq!(p["address"], "127.0.0.1:1");
        assert!(!p.to_string().contains("secret"));
    }
}
