use cm_model::{Proxy, ProxyCredentials, ProxyProtocol, authority};
use cm_proto::method;
use cm_proto::{ApiError, ErrorCode, InstanceView, NewProxy, ProxyTarget};

use super::accounts::find_proxy;
use super::proxy_link::read_link;
use crate::app::{App, Failure};
use crate::cli::ProxyCommand;
use crate::i18n::Texts;
use crate::output::{GOOD, Table, print_json};
use crate::terminal::read_secret;

pub(crate) async fn run(app: &mut App, command: ProxyCommand) -> Result<i32, Failure> {
    match command {
        ProxyCommand::List { json } => list(app, json).await,
        ProxyCommand::Add {
            name,
            address,
            user,
            link,
        } => match link {
            Some(link) => add_from_link(app, name, link).await,
            // clap asks for the address when there is no link.
            None => add(app, name, address.as_deref().unwrap_or_default(), user).await,
        },
        ProxyCommand::Test { name } => test(app, &name).await,
        ProxyCommand::Remove { name } => {
            let proxy = find_proxy(app, &name).await?;
            app.call::<method::ProxyDelete>(ProxyTarget { id: proxy.id })
                .await?;
            println!(
                "{}",
                app.texts()
                    .format("proxy.removed", &[("name", &proxy.name)])
            );
            Ok(0)
        }
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let proxies = app.call::<method::ProxyList>(()).await?;
    if json {
        print_json(&proxies)?;
        return Ok(0);
    }
    let instances = app.call::<method::InstanceList>(()).await?;
    let texts = app.texts();
    if proxies.is_empty() {
        println!("{}", texts.get("proxy.none"));
        return Ok(0);
    }
    anstream::print!("{}", proxies_table(texts, &proxies, &instances).render());
    Ok(0)
}

fn proxies_table(texts: Texts, proxies: &[Proxy], instances: &[InstanceView]) -> Table {
    let headers = [
        "proxy.name",
        "proxy.protocol",
        "proxy.address",
        "proxy.password",
        "proxy.accounts",
    ]
    .iter()
    .map(|key| texts.get(key).to_owned())
    .collect();
    let mut table = Table::new(headers);
    for proxy in proxies {
        let users: Vec<String> = instances
            .iter()
            .filter(|view| view.instance.proxy_id == Some(proxy.id))
            .map(|view| view.instance.slot.command())
            .collect();
        // Only SOCKS5 has a separate user name and password; other links carry their secrets.
        let password = match (proxy.protocol, proxy.has_credentials) {
            (ProxyProtocol::Socks5, true) => texts.get("word.yes"),
            (ProxyProtocol::Socks5, false) => texts.get("word.no"),
            _ => "—",
        };
        table.push(vec![
            proxy.name.to_string(),
            protocol_summary(proxy),
            authority(&proxy.host, proxy.port),
            password.to_owned(),
            if users.is_empty() {
                "—".to_owned()
            } else {
                users.join(", ")
            },
        ]);
    }
    table
}

/// How a protocol is written for people.
fn protocol_name(protocol: ProxyProtocol) -> &'static str {
    match protocol {
        ProxyProtocol::Socks5 => "SOCKS5",
        ProxyProtocol::Http => "HTTP",
        ProxyProtocol::Shadowsocks => "Shadowsocks",
        ProxyProtocol::Vmess => "VMess",
        ProxyProtocol::Vless => "VLESS",
        ProxyProtocol::Trojan => "Trojan",
        ProxyProtocol::Hysteria2 => "Hysteria2",
        ProxyProtocol::Wireguard => "WireGuard",
    }
}

/// The protocol and its transport, such as "VLESS · REALITY · TCP".
fn protocol_summary(proxy: &Proxy) -> String {
    let name = protocol_name(proxy.protocol);
    // The daemon checks the detail too; anything else could steer the terminal.
    match proxy
        .detail
        .as_deref()
        .filter(|detail| Proxy::is_valid_detail(detail))
    {
        Some(detail) => format!("{name} · {detail}"),
        None => name.to_owned(),
    }
}

fn added_message(texts: Texts, proxy: &Proxy) -> String {
    let address = authority(&proxy.host, proxy.port);
    if proxy.protocol == ProxyProtocol::Socks5 {
        texts.format(
            "proxy.added",
            &[("name", &proxy.name), ("address", &address)],
        )
    } else {
        texts.format(
            "proxy.added_protocol",
            &[
                ("name", &proxy.name),
                ("protocol", &protocol_summary(proxy)),
                ("address", &address),
            ],
        )
    }
}

async fn add(
    app: &mut App,
    name: String,
    address: &str,
    user: Option<String>,
) -> Result<i32, Failure> {
    let (host, port) = split_address(app.texts(), address)?;
    let credentials = match user {
        Some(username) => {
            let question = app
                .texts()
                .format("proxy.password_prompt", &[("user", &username)]);
            let password = read_secret(question)
                .await
                .map_err(|error| Failure::Message(error.to_string()))?
                .ok_or(Failure::Exit(130))?;
            Some(ProxyCredentials { username, password })
        }
        None => None,
    };
    let proxy = app
        .call::<method::ProxyCreate>(NewProxy {
            name,
            host,
            port,
            credentials,
            link: None,
        })
        .await?;
    println!("{}", added_message(app.texts(), &proxy));
    Ok(0)
}

/// Adds a proxy from a share link or Xray outbound JSON, which the daemon reads.
async fn add_from_link(app: &mut App, name: String, link: String) -> Result<i32, Failure> {
    // Connecting first asks in the language the user picked, and before anything is typed.
    app.client().await?;
    let mut link = read_link(app.texts(), link).await?;
    let proxy = app
        .call::<method::ProxyCreate>(NewProxy {
            name,
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(std::mem::take(&mut *link)),
        })
        .await?;
    println!("{}", added_message(app.texts(), &proxy));
    Ok(0)
}

/// Asks for the exit address through the proxy: "Connected · IP · country · latency".
async fn test(app: &mut App, name: &str) -> Result<i32, Failure> {
    let proxy = find_proxy(app, name).await?;
    let check = app
        .call::<method::ProxyTest>(ProxyTarget { id: proxy.id })
        .await?;
    let texts = app.texts();
    let line = match &check.country {
        Some(country) => texts.format(
            "proxy.connected",
            &[
                ("ip", &check.exit_ip),
                ("country", country),
                ("latency", &check.latency_ms),
            ],
        ),
        None => texts.format(
            "proxy.connected_no_country",
            &[("ip", &check.exit_ip), ("latency", &check.latency_ms)],
        ),
    };
    anstream::println!("{GOOD}{line}{GOOD:#}");
    Ok(0)
}

/// Splits `host:port` or `[ipv6]:port`. The daemon checks the host itself.
fn split_address(texts: Texts, address: &str) -> Result<(String, u16), Failure> {
    let address = address.trim();
    // Never repeat a link back: it holds the proxy's secrets.
    if address.contains("://") || address.starts_with('{') {
        return Err(Failure::Message(
            texts.get("proxy.address_is_link").to_owned(),
        ));
    }
    let parts = match address.strip_prefix('[') {
        Some(rest) => rest
            .split_once("]:")
            .map(|(host, port)| (format!("[{host}]"), port)),
        None => address
            .rsplit_once(':')
            .filter(|(host, _)| !host.contains(':'))
            .map(|(host, port)| (host.to_owned(), port)),
    };
    let Some((host, port)) = parts else {
        return Err(Failure::Message(
            texts.format("proxy.address_invalid", &[("address", &address)]),
        ));
    };
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| {
            Failure::Api(ApiError::new(
                ErrorCode::InvalidPort,
                "the port must be 1 to 65535",
            ))
        })?;
    Ok((host, port))
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use cm_model::{Host, Language, ProxyId, ProxyName};
    use jiff::Timestamp;

    use super::*;

    const PROTOCOLS: [&str; 8] = [
        "socks5",
        "http",
        "shadowsocks",
        "vmess",
        "vless",
        "trojan",
        "hysteria2",
        "wireguard",
    ];

    fn proxy(name: &str, protocol: ProxyProtocol, detail: Option<&str>) -> Proxy {
        Proxy {
            id: ProxyId::generate(),
            name: ProxyName::parse(name).unwrap(),
            host: Host::parse("node.example.com").unwrap(),
            port: NonZeroU16::new(443).unwrap(),
            has_credentials: false,
            protocol,
            detail: detail.map(str::to_owned),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn every_protocol_has_its_usual_spelling() {
        let names: Vec<&str> = PROTOCOLS
            .iter()
            .map(|text| protocol_name(ProxyProtocol::parse(text).unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                "SOCKS5",
                "HTTP",
                "Shadowsocks",
                "VMess",
                "VLESS",
                "Trojan",
                "Hysteria2",
                "WireGuard",
            ]
        );
        for text in PROTOCOLS {
            let protocol = ProxyProtocol::parse(text).unwrap();
            assert_eq!(
                protocol_name(protocol).to_ascii_lowercase(),
                protocol.as_str()
            );
        }
    }

    #[test]
    fn the_list_shows_each_protocol_and_passwords_only_for_socks5() {
        let mut home = proxy("home", ProxyProtocol::Socks5, None);
        home.has_credentials = true;
        let proxies = [
            home,
            proxy("plain", ProxyProtocol::Socks5, None),
            proxy("tokyo", ProxyProtocol::Vless, Some("REALITY · TCP")),
            proxy("hk", ProxyProtocol::Hysteria2, None),
            proxy("odd", ProxyProtocol::Trojan, Some("\u{1b}[2J")),
        ];
        let table = proxies_table(Texts::new(Language::En), &proxies, &[]).render();
        let table = anstream::adapter::strip_str(&table).to_string();
        let lines: Vec<&str> = table.lines().map(str::trim_end).collect();
        assert_eq!(
            lines,
            [
                "NAME   PROTOCOL               ADDRESS               PASSWORD  ACCOUNTS",
                "home   SOCKS5                 node.example.com:443  yes       —",
                "plain  SOCKS5                 node.example.com:443  no        —",
                "tokyo  VLESS · REALITY · TCP  node.example.com:443  —         —",
                "hk     Hysteria2              node.example.com:443  —         —",
                "odd    Trojan                 node.example.com:443  —         —",
            ],
            "{table}"
        );
    }

    #[test]
    fn adding_names_the_protocol_unless_it_is_socks5() {
        let texts = Texts::new(Language::En);
        assert_eq!(
            added_message(texts, &proxy("home", ProxyProtocol::Socks5, None)),
            "Added proxy server home (node.example.com:443)."
        );
        assert_eq!(
            added_message(
                texts,
                &proxy("tokyo", ProxyProtocol::Vless, Some("REALITY · TCP"))
            ),
            "Added proxy server tokyo (VLESS · REALITY · TCP · node.example.com:443)."
        );
        let zh_tw = Texts::new(Language::ZhTw);
        assert_eq!(
            added_message(zh_tw, &proxy("hk", ProxyProtocol::Hysteria2, None)),
            "已加入代理伺服器「hk」（Hysteria2 · node.example.com:443）。"
        );
    }

    #[test]
    fn a_link_given_as_an_address_is_not_repeated() {
        let texts = Texts::new(Language::En);
        for address in [
            "vless://secret-uuid@example.com:443",
            "{\"type\":\"trojan\",\"password\":\"secret-uuid\"}",
        ] {
            let Err(Failure::Message(message)) = split_address(texts, address) else {
                panic!("{address} was accepted");
            };
            assert!(message.contains("--link -"), "{message}");
            assert!(!message.contains("secret"), "{message}");
        }
    }

    #[test]
    fn splits_host_and_port() {
        let texts = Texts::new(Language::En);
        let parsed = |address| split_address(texts, address).ok();
        assert_eq!(parsed("127.0.0.1:1080"), Some(("127.0.0.1".into(), 1080)));
        assert_eq!(
            parsed("proxy.example.com:443"),
            Some(("proxy.example.com".into(), 443))
        );
        assert_eq!(parsed("[::1]:1080"), Some(("[::1]".into(), 1080)));
        assert_eq!(parsed("::1:1080"), None);
        assert_eq!(parsed("example.com"), None);
        assert_eq!(parsed("example.com:0"), None);
        assert_eq!(parsed("example.com:70000"), None);
    }
}
