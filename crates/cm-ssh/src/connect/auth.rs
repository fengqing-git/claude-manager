//! Signing in at one hop: public key (RSA with the best hash the server takes) or password,
//! falling back to keyboard-interactive for servers that only offer that.

use std::sync::Arc;

use russh::MethodKind;
use russh::client::{AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg};
use secrecy::{ExposeSecret, SecretString};

use crate::connect::handler::ClientHandler;
use crate::error::Error;
use crate::route::{Credentials, Hop};

/// Rounds of keyboard-interactive prompts we answer before giving up.
const MAX_PROMPT_ROUNDS: usize = 6;
const MAX_PROMPTS: usize = 16;

pub(crate) async fn sign_in(handle: &mut Handle<ClientHandler>, hop: &Hop) -> Result<(), Error> {
    let is_signed_in = match &hop.credentials {
        Credentials::Key(key) => with_key(handle, &hop.user, key).await?,
        Credentials::Password(password) => with_password(handle, &hop.user, password).await?,
    };
    if is_signed_in {
        Ok(())
    } else {
        Err(Error::AuthFailed {
            user: hop.user.clone(),
        })
    }
}

async fn with_key(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    key: &Arc<PrivateKey>,
) -> Result<bool, Error> {
    if !key.algorithm().is_rsa() {
        let key = PrivateKeyWithHashAlg::new(Arc::clone(key), None);
        return Ok(handle.authenticate_publickey(user, key).await?.success());
    }
    // `Some(None)`: the server only takes SHA-1 signatures. `None`: it announced nothing, so
    // it may predate rsa-sha2; try SHA-256 first anyway and SHA-1 only after that.
    let hashes = match handle.best_supported_rsa_hash().await? {
        Some(Some(hash)) => vec![Some(hash)],
        Some(None) => vec![None],
        None => vec![Some(HashAlg::Sha256), None],
    };
    for hash in hashes {
        let attempt = PrivateKeyWithHashAlg::new(Arc::clone(key), hash);
        if handle
            .authenticate_publickey(user, attempt)
            .await?
            .success()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn with_password(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    password: &SecretString,
) -> Result<bool, Error> {
    let result = handle
        .authenticate_password(user, password.expose_secret())
        .await?;
    let remaining = match result {
        AuthResult::Success => return Ok(true),
        AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods,
    };
    if !remaining.contains(&MethodKind::KeyboardInteractive) {
        return Ok(false);
    }
    keyboard_interactive(handle, user, password).await
}

/// Answers every prompt with the password: servers with `PasswordAuthentication no` but
/// PAM behind keyboard-interactive ask for exactly that.
async fn keyboard_interactive(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    password: &SecretString,
) -> Result<bool, Error> {
    let mut reply = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await?;
    for _ in 0..MAX_PROMPT_ROUNDS {
        match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                if prompts.len() > MAX_PROMPTS {
                    return Ok(false);
                }
                let answers = prompts
                    .iter()
                    .map(|_| password.expose_secret().to_owned())
                    .collect();
                reply = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await?;
            }
        }
    }
    Ok(false)
}
