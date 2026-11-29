//! The catalog entry of the built-in `cm-feedback` server (`crate::feedback::claude`): on for
//! every account until turned off, reached in Linux through the bridge and answered by the
//! daemon itself.

use cm_instance::MCP_BRIDGE;
use cm_proto::McpTransport;

use super::discovery::{Discovered, Scope};
use super::spec::{Secrets, Spec};
pub(crate) use crate::feedback::claude::{ALLOW_RULE, SERVER_ID as ID, SERVER_NAME as NAME};

pub(super) fn discovered() -> Discovered {
    let args = vec!["connect".to_owned(), ID.to_owned()];
    Discovered {
        id: ID.to_owned(),
        name: NAME.to_owned(),
        scope: Scope::BuiltIn,
        spec: Ok(Spec::Stdio {
            command: MCP_BRIDGE.to_owned(),
            args: args.clone(),
            env: Secrets::default(),
        }),
        view: McpTransport::Stdio {
            command: MCP_BRIDGE.to_owned(),
            args,
            env_names: Vec::new(),
        },
    }
}
