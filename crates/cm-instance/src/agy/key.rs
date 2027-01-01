//! The person's API key for agy: kept in one file in the account's Linux (`key.sh`), from which
//! our launcher hands it to agy, and nowhere else. Nothing here ever gives it back.

use std::fmt::{self, Write as _};
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{GuestClient, RunOpts};
use url::Url;

use super::settings;
use crate::error::{InstanceError, Result};
use crate::store::UserRecord;

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_KEY: usize = 4096;
const MAX_ADDRESS: usize = 2048;

/// A key, and where it is for. `Debug` has neither.
pub(super) struct Key {
    key: String,
    address: Option<Url>,
}

impl fmt::Debug for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Key(..)")
    }
}

impl Key {
    /// `base_url`: where requests go instead of to Google. Whoever took both from the person has
    /// checked them; here it only counts that each is a line of its own in the file.
    pub(super) fn new(key: &str, base_url: Option<&str>) -> Result<Self> {
        let key = key.trim();
        let is_word = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_graphic());
        if !is_word || key.len() > MAX_KEY {
            return Err(refused("the key is not a single word"));
        }
        let address = base_url
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(address)
            .transpose()?;
        Ok(Self {
            key: key.to_owned(),
            address,
        })
    }

    /// The file, which the launcher and `sign_in.sh` read line by line.
    pub(super) fn file(&self) -> String {
        let mut file = format!("key={}\n", self.key);
        if let Some(address) = &self.address {
            let base = address.as_str().trim_end_matches('/');
            let _ = write!(file, "base={base}\nhost={}\n", host(address));
        }
        file.push_str("end\n");
        file
    }
}

fn refused(detail: &str) -> InstanceError {
    InstanceError::GuestCommand {
        action: "keeping the API key for agy",
        detail: detail.to_owned(),
    }
}

/// agy puts `/v1beta` after the address itself, so one that was copied with it loses it.
fn address(text: &str) -> Result<Url> {
    let mut url = Url::parse(text)
        .ok()
        .filter(|url| matches!(url.scheme(), "https" | "http") && url.has_host())
        .filter(|url| url.username().is_empty() && url.password().is_none())
        .filter(|url| url.query().is_none() && url.fragment().is_none())
        .filter(|url| url.as_str().len() <= MAX_ADDRESS)
        .ok_or_else(|| refused("the address is not one of a web server"))?;
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix("/v1beta").unwrap_or(path);
    let path = path.trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url)
}

/// With its port, where the address names one.
fn host(address: &Url) -> String {
    let host = address.host_str().unwrap_or_default();
    match address.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// Has agy go by `key` from now on. When it fails, all is as it was; with `AgyError::Settings`
/// when agy cannot read the person's settings.
pub(super) async fn keep(client: &GuestClient, user: &UserRecord, key: &Key) -> Result<()> {
    run(client, user, "keep", key.file().into()).await
}

/// Has agy go by no key. That is gone after it in any case, also with `AgyError::Settings`.
pub(super) async fn forget(client: &GuestClient, user: &UserRecord) -> Result<()> {
    run(client, user, "forget", Bytes::new()).await
}

async fn run(client: &GuestClient, user: &UserRecord, what: &str, input: Bytes) -> Result<()> {
    let options = RunOpts {
        timeout: TIMEOUT,
        ..RunOpts::sudo()
    };
    let output = client
        .run_with_input(&script("", user, what), input, options)
        .await?;
    let action = match what {
        "keep" => "keeping the API key for agy",
        _ => "deleting the API key for agy",
    };
    settings::outcome(action, &output)
}

/// `root` is empty but for the tests.
pub(super) fn script(root: &str, user: &UserRecord, what: &str) -> String {
    let uid = user.uid.to_string();
    let variables = [
        ("root", root),
        ("uid", uid.as_str()),
        ("home", user.home.as_str()),
        ("what", what),
    ];
    super::script("key", &variables, include_str!("key.sh"))
}
