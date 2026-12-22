//! `system.*` and the preferences: no folders or process id, whose paths name the computer's
//! user; the heavy checks shared; the settings only the person turns on or off left to them,
//! and voice input's neither changed nor read.

use cm_model::{Preferences, VoicePreferences};
use cm_plugin_channel::ApiError;
use cm_proto::method::{Method, PrefsUpdate, SystemDiskUsage, SystemDoctor};
use cm_proto::{Check as DoctorCheck, SystemStatus};
use serde_json::Value;

use super::{Call, cut, refused};

/// The parameters of a doctor's check that never hold a path.
const PLAIN_PARAMS: &[&str] = &[
    "commands",
    "entitlements",
    "free",
    "mode",
    "protocol",
    "proxyEngine",
    "reason",
    "version",
];

pub(super) async fn status(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, |status: &mut SystemStatus| {
        status.data_dir.clear();
        status.log_dir.clear();
        status.pid = 0;
    })
}

fn cut_doctor(checks: &mut [DoctorCheck]) {
    for check in checks {
        check
            .params
            .retain(|key, _| PLAIN_PARAMS.contains(&key.as_str()));
        // Fixes name folders too, such as `chmod 700 <the data folder>`.
        check.fix = None;
    }
}

pub(super) async fn doctor(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let ask = async {
        cut(
            call.daemon(params).await?,
            |checks: &mut Vec<DoctorCheck>| {
                cut_doctor(checks);
            },
        )
    };
    call.shared().answer(SystemDoctor::NAME, ask).await
}

pub(super) async fn disk_usage(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    call.shared()
        .answer(SystemDiskUsage::NAME, call.daemon(params))
        .await
}

/// Where the person's voice goes and the words they taught it are theirs, and so are the
/// organizations they agreed for (`docs/cross-account.md`): plugins read the defaults in their
/// place.
pub(super) fn cut_prefs(preferences: &mut Preferences) {
    preferences.voice = VoicePreferences::default();
    preferences.cross_account_consents.clear();
}

/// What answers with all preferences: `prefs.get` and setting or clearing the wallpaper.
pub(super) async fn prefs(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, cut_prefs)
}

pub(super) async fn update_prefs(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let patch = super::params::<PrefsUpdate>(&params)?;
    let persons = [
        ("conversationSync", patch.conversation_sync.is_some()),
        (
            "conversationSyncIntroduced",
            patch.conversation_sync_introduced.is_some(),
        ),
        ("copyFromLinux", patch.copy_from_linux.is_some()),
        // What they are told of, plugins' own notifications among it.
        ("notices", patch.notices.is_some()),
        ("onboardingDone", patch.onboarding_done.is_some()),
        ("shareWithMac", patch.share_with_mac.is_some()),
        // The addresses in it are where the saved keys and what the person says go.
        ("voice", patch.voice.is_some()),
    ];
    if let Some((field, _)) = persons.into_iter().find(|(_, is_given)| *is_given) {
        return Err(refused(
            "only_the_person",
            Some(field),
            format!("only the person changes `{field}`"),
        ));
    }
    prefs(call, params).await
}
