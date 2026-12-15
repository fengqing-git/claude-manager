//! `clock`: answered by the host itself.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use wasmtime::component::types::ComponentFunc;
use wasmtime::component::{LinkerInstance, Type, Val};

use super::Host;
use crate::state::State;

/// Sleeps longer than this end early; the plugin sleeps again if it must.
const LONGEST_SLEEP: Duration = Duration::from_secs(24 * 60 * 60);

pub(super) fn now_fits(ty: &ComponentFunc) -> bool {
    ty.params().next().is_none()
        && matches!(ty.results().collect::<Vec<_>>().as_slice(), [Type::U64])
}

pub(super) fn sleep_fits(ty: &ComponentFunc) -> bool {
    matches!(
        ty.params().map(|(_, ty)| ty).collect::<Vec<_>>().as_slice(),
        [Type::U64]
    ) && ty.results().next().is_none()
}

/// Unix time in milliseconds.
pub(super) fn now(instance: &mut LinkerInstance<'_, State>) -> wasmtime::Result<()> {
    instance.func_new("now", |_, _, _, results| {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        results[0] = Val::U64(u64::try_from(since.as_millis()).unwrap_or(u64::MAX));
        Ok(())
    })
}

pub(super) fn sleep(instance: &mut LinkerInstance<'_, State>, host: &Host) -> wasmtime::Result<()> {
    let busy = std::sync::Arc::clone(&host.busy);
    instance.func_new_concurrent("sleep", move |_, _, params, _| {
        let busy = std::sync::Arc::clone(&busy);
        let duration = match params {
            [Val::U64(ms)] => Duration::from_millis(*ms).min(LONGEST_SLEEP),
            _ => Duration::ZERO,
        };
        Box::pin(async move {
            tokio::time::sleep(duration).await;
            busy.waited();
            Ok(())
        })
    })
}
