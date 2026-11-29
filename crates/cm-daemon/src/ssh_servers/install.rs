//! `sshServer.installKey`, and putting a generated key on a server when it is added: sign
//! in once with a password the user gave (kept nowhere), add the public key to
//! `authorized_keys`, and check that the key signs in.

use std::sync::Arc;

use cm_proto::{ApiError, ErrorCode, InstallSshKey, SshServer};
use cm_store::{SshAuthRecord, SshServerRecord};
use secrecy::SecretString;
use zeroize::Zeroizing;

use super::keychain::Secret;
use super::routes::{Last, trusted_key};
use super::views::view;
use super::{SshServers, auth, errors};

impl SshServers {
    pub(crate) async fn install_key(&self, params: InstallSshKey) -> Result<SshServer, ApiError> {
        let loaded = self.load().await?;
        let id = params.server;
        let record = loaded
            .server(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found("SSH server", id))?;
        let SshAuthRecord::Key { public_key, .. } = &record.auth else {
            return Err(ApiError::invalid_request(
                "the server signs in with a password; there is no key to install",
            ));
        };
        let Ok(Secret::PrivateKey(text)) = self.keychain.read(id).await else {
            return Err(ApiError::new(
                ErrorCode::KeychainFailed,
                "the server's key could not be read from the keychain",
            ));
        };
        let password = SecretString::from(params.password.expose());
        self.install(&record, &loaded.servers, &password, public_key, &text)
            .await?;
        tracing::info!(server = %id, "installed an SSH server's key");
        Ok(view(&record, loaded.accounts(id)))
    }

    /// Signs in once with `password`, adds `public_key` to `authorized_keys`, and checks that
    /// the key (`private_key`) now signs in.
    pub(crate) async fn install(
        &self,
        record: &SshServerRecord,
        servers: &[SshServerRecord],
        password: &SecretString,
        public_key: &str,
        private_key: &Zeroizing<String>,
    ) -> Result<(), ApiError> {
        let host_key = trusted_key(record).map_err(|refused| refused.api)?;
        let last = Last {
            credentials: auth::password_credentials(password),
            host_key: cm_ssh::HostKeyCheck::Expect(host_key.clone()),
        };
        let route = self
            .route_to(record, servers, last)
            .await
            .map_err(|refused| refused.api)?;
        let options = cm_ssh::ConnectOptions::default();
        let (connection, _) = cm_ssh::Connection::open(&route, &options)
            .await
            .map_err(|error| errors::api(&error, &record.host))?;
        let installed = cm_ssh::install_public_key(&connection, public_key).await;
        connection.disconnect().await;
        installed.map_err(|error| install_failed(&errors::detail(&error)))?;
        let key = cm_ssh::decode_private_key(private_key, None)
            .map_err(|error| errors::api(&error, &record.host))?;
        let last = Last {
            credentials: cm_ssh::Credentials::Key(Arc::new(key)),
            host_key: cm_ssh::HostKeyCheck::Expect(host_key),
        };
        let route = self
            .route_to(record, servers, last)
            .await
            .map_err(|refused| refused.api)?;
        match cm_ssh::Connection::open(&route, &options).await {
            Ok((connection, _)) => {
                connection.disconnect().await;
                Ok(())
            }
            Err(cm_ssh::Error::AuthFailed { .. }) => Err(install_failed(
                "the server still refuses the key after it was added.",
            )),
            Err(error) => Err(install_failed(&errors::detail(&error))),
        }
    }
}

fn install_failed(detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::SshKeyInstallFailed,
        "the key could not be added to the server",
    )
    .with_param("detail", detail)
}
