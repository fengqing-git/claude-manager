use super::super::runtime_cdp::Cdp;
use super::Result;
use cm_model::InstanceId;
use cm_netstack::{ProxyAuth, ProxyConfig};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub(super) version: u8,
    pub(super) bundle: PathBuf,
    pub(super) launcher: PathBuf,
    pub(super) output: PathBuf,
    pub(super) control: PathBuf,
    pub(super) origin: String,
    pub(super) local_origin: String,
    pub(super) proxy_port: u16,
    pub(super) username: String,
    pub(super) password: String,
    pub(super) canary: PathBuf,
    pub(super) probe_expression: String,
    pub(super) storage_expression: String,
    pub(super) turn_expression: String,
    #[serde(default)]
    pub(super) packet_capture_gate: bool,
}

impl Config {
    pub(super) fn load() -> Result<Self> {
        let path = std::env::var_os("BROWSER_NATIVE_ACCEPTANCE_CONFIG")
            .ok_or_else(|| io::Error::other("private acceptance configuration required"))?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let metadata = file.metadata()?;
        ensure(
            metadata.is_file()
                && metadata.nlink() == 1
                && metadata.mode() & 0o077 == 0
                && metadata.uid() == nix::unistd::geteuid().as_raw()
                && metadata.len() <= 65536,
            "configuration must be a private, owned regular file",
        )?;
        let mut data = Vec::new();
        file.take(65537).read_to_end(&mut data)?;
        ensure(
            data.len() <= 65536,
            "configuration grew beyond its size limit",
        )?;
        let value: Self = serde_json::from_slice(&data)?;
        let origin = url::Url::parse(&value.origin)?;
        let local = url::Url::parse(&value.local_origin)?;
        let directory = std::fs::symlink_metadata(&value.output)?;
        let marker: Value = serde_json::from_slice(&std::fs::read(
            value.output.join(".cm-native-acceptance.json"),
        )?)?;
        ensure(
            value.version == 1
                && value.output.canonicalize()? == value.output
                && directory.is_dir()
                && directory.mode() & 0o077 == 0
                && directory.uid() == metadata.uid()
                && value.control.parent() == Some(value.output.as_path())
                && value.canary.parent() == Some(value.output.as_path())
                && value.canary.is_file()
                && origin.scheme() == "https"
                && origin.host_str() == Some("example.com")
                && origin.username().is_empty()
                && origin.password().is_none()
                && origin.query().is_none()
                && origin.fragment().is_none()
                && origin.path() == "/"
                && value.proxy_port != 0
                && value.username.len() == 32
                && value.password.len() == 64
                && local.scheme() == "http"
                && local.host_str() == Some("127.0.0.1")
                && local.port().is_some()
                && local.username().is_empty()
                && local.password().is_none()
                && local.path() == "/"
                && local.query().is_none()
                && local.fragment().is_none()
                && marker == json!({"owner":"claude-manager/native-acceptance-v1"}),
            "configuration scope differs from the dedicated native fixture",
        )?;
        Ok(value)
    }

    pub(super) async fn account_proxy(
        &self,
        account: InstanceId,
        replace: bool,
    ) -> Result<ProxyConfig> {
        let value = self
            .rpc(json!({"op":"account_proxy","account":account,"replace":replace}))
            .await?;
        let port = value["port"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port != 0)
            .ok_or_else(|| io::Error::other("invalid dedicated proxy port"))?;
        let credential = |key: &str, length| -> Result<String> {
            let value = value[key]
                .as_str()
                .ok_or_else(|| io::Error::other("missing dedicated proxy credential"))?;
            ensure(
                value.len() == length
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
                "invalid dedicated proxy credential",
            )?;
            Ok(value.to_owned())
        };
        Ok(ProxyConfig {
            host: "127.0.0.1".into(),
            port,
            auth: Some(ProxyAuth {
                username: credential("username", 32)?,
                password: credential("password", 64)?.into(),
            }),
        })
    }

    pub(super) async fn begin_route(
        &self,
        account: InstanceId,
        phase: u8,
        step: &str,
    ) -> Result<String> {
        let value = self
            .rpc(json!({"op":"route_begin","account":account,"phase":phase,"step":step}))
            .await?;
        let token = value["token"]
            .as_str()
            .ok_or_else(|| io::Error::other("missing proxy routing token"))?;
        ensure(
            token.len() == 32
                && token
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "invalid proxy routing token",
        )?;
        Ok(token.to_owned())
    }

    pub(super) async fn finish_route(&self, token: &str, fetch: Value) -> Result<Value> {
        let value = self
            .rpc(json!({"op":"route_finish","token":token,"fetch":fetch}))
            .await?;
        ensure(
            value["verified"] == true,
            "dedicated proxy routing was not verified",
        )?;
        Ok(value)
    }

    pub(super) async fn rpc(&self, mut request: Value) -> Result<Value> {
        request["v"] = json!(1);
        let data = serde_json::to_vec(&request)?;
        ensure(
            data.len() <= 16 * 1024 * 1024,
            "fixture request exceeds its bound",
        )?;
        timeout(Duration::from_secs(30), async {
            let mut socket = tokio::net::UnixStream::connect(&self.control).await?;
            socket.write_u32(data.len() as u32).await?;
            socket.write_all(&data).await?;
            let size = socket.read_u32().await? as usize;
            ensure(
                size > 0 && size <= 1024 * 1024,
                "fixture response exceeds its bound",
            )?;
            let mut bytes = vec![0; size];
            socket.read_exact(&mut bytes).await?;
            let value: Value = serde_json::from_slice(&bytes)?;
            ensure(
                value["ok"] == true,
                &format!("fixture rejected request: {}", value["error"]),
            )?;
            Ok(value["result"].clone())
        })
        .await?
    }

    pub(super) async fn observe(
        &self,
        account: InstanceId,
        phase: u8,
        kind: &str,
        value: &Value,
    ) -> Result<()> {
        self.rpc(
            json!({"op":"observation","account":account,"phase":phase,"kind":kind,"value":value}),
        )
        .await?;
        Ok(())
    }
}

pub(super) fn ensure(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(io::Error::other(message).into())
    }
}

pub(super) async fn page(cdp: &mut Cdp, url: &str) -> Result<(String, String)> {
    timeout(Duration::from_secs(20), async {
        loop {
            let targets = cdp.call("Target.getTargets", json!({}), None).await?;
            if let Some(target) = targets["targetInfos"].as_array().and_then(|items| {
                items
                    .iter()
                    .find(|item| item["type"] == "page" && item["url"] == url)
            }) {
                let target = target["targetId"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("missing target ID"))?
                    .to_owned();
                let attached = cdp
                    .call(
                        "Target.attachToTarget",
                        json!({"targetId":target,"flatten":true}),
                        None,
                    )
                    .await?;
                let session = attached["sessionId"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("missing session ID"))?
                    .to_owned();
                return Ok((target, session));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await?
}

pub(super) async fn document(cdp: &mut Cdp, session: &str, url: &str) -> Result<Value> {
    timeout(Duration::from_secs(30), async {
        loop {
            let value = cdp.evaluate(session, "({url:location.href,title:document.title,ready:document.readyState,secure:isSecureContext})").await?;
            if value["url"] == url && value["ready"] == "complete" { return Ok(value); }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }).await?
}
