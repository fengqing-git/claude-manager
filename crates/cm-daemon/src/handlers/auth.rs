//! `auth.*`, `profile.*`: the person's Claude Manager account, through the server
//! (`crate::auth`). Every change is published as `auth.changed`.

use cm_proto::{
    ApiError, AuthStatus, BrowserLink, LinkedIdentity, Passkey, PasskeyTarget, RegisterAccount,
    SendAuthCode, SetAvatar, SignIn, SignInOptions, StartWebSignIn, UpdateProfile,
};

use crate::daemon::Daemon;

pub(crate) async fn status(daemon: &Daemon) -> Result<AuthStatus, ApiError> {
    Ok(daemon.auth.status())
}

pub(crate) async fn sign_in_options(daemon: &Daemon) -> Result<SignInOptions, ApiError> {
    daemon.auth.sign_in_options().await
}

pub(crate) async fn send_code(daemon: &Daemon, params: SendAuthCode) -> Result<(), ApiError> {
    daemon.auth.send_code(params).await
}

pub(crate) async fn register(
    daemon: &Daemon,
    params: RegisterAccount,
) -> Result<AuthStatus, ApiError> {
    daemon.auth.register(params).await
}

pub(crate) async fn login(daemon: &Daemon, params: SignIn) -> Result<AuthStatus, ApiError> {
    daemon.auth.login(params).await
}

/// Answers where the browser goes; the sign-in ends with the daemon at the latest.
pub(crate) async fn start_web_sign_in(
    daemon: &Daemon,
    params: StartWebSignIn,
) -> Result<BrowserLink, ApiError> {
    daemon
        .auth
        .start_web_sign_in(params, &daemon.shutdown)
        .await
}

pub(crate) fn cancel_web_sign_in(daemon: &Daemon) -> Result<AuthStatus, ApiError> {
    daemon.auth.cancel_web_sign_in()
}

pub(crate) async fn passkeys(daemon: &Daemon) -> Result<Vec<Passkey>, ApiError> {
    daemon.auth.passkeys().await
}

pub(crate) async fn remove_passkey(daemon: &Daemon, params: PasskeyTarget) -> Result<(), ApiError> {
    daemon.auth.remove_passkey(params).await
}

pub(crate) async fn add_passkey(daemon: &Daemon) -> Result<BrowserLink, ApiError> {
    daemon.auth.add_passkey().await
}

pub(crate) async fn identities(daemon: &Daemon) -> Result<Vec<LinkedIdentity>, ApiError> {
    daemon.auth.identities().await
}

/// Signs out; whatever runs stops right after (nothing may run while nobody is signed in).
pub(crate) async fn logout(daemon: &Daemon) -> Result<AuthStatus, ApiError> {
    daemon.auth.logout().await
}

pub(crate) async fn update_profile(
    daemon: &Daemon,
    params: UpdateProfile,
) -> Result<AuthStatus, ApiError> {
    daemon.auth.update_profile(params).await
}

pub(crate) async fn set_avatar(daemon: &Daemon, params: SetAvatar) -> Result<AuthStatus, ApiError> {
    daemon.auth.set_avatar(params).await
}

pub(crate) async fn remove_avatar(daemon: &Daemon) -> Result<AuthStatus, ApiError> {
    daemon.auth.remove_avatar().await
}
