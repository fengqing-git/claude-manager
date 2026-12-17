//! The gate every call and subscription of a plugin passes, its checks in a fixed order
//! (`docs/plugins.md`). Nothing gets through that the registry does not name.

use std::sync::{Arc, Mutex, PoisonError};

use cm_model::InstanceId;
use cm_plugin_channel::{ApiError, Call, OFFICIAL_PREFIX, PluginKind, host};
use cm_proto::plugin_api::{self, EventExposure, Exposed, Exposure, RateGroup, Scope};
use serde_json::Value;
use tokio::time::Instant;

use super::checks::Check;
use super::errors;
use super::grant::{Grant, Service, Tier};
use super::host::Host;
use super::official;
use super::rate::{Bucket, Limiter};
use super::registry::{self, EventTarget, NEVER_PREFIXES, Target};

/// Most event names one subscription may list.
pub(crate) const MAX_EVENT_NAMES: usize = 64;

/// A call that passed the gate.
#[derive(Debug)]
pub(crate) enum Cleared {
    /// A daemon method, its account parameter replaced by the id it named; with a check of its
    /// own, that check answers it.
    Method {
        exposed: &'static Exposed,
        params: Value,
        check: Option<Check>,
    },
    /// A service of the host, by its name in [`host`].
    Service { name: &'static str, params: Value },
    /// A call only native official plugins have, by its name in [`official::CALLS`].
    Official { name: &'static str, params: Value },
}

/// One event a subscription asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) api: &'static str,
    pub(crate) target: EventTarget,
}

/// What one subscription asked for, each once.
#[derive(Debug, Default)]
pub(crate) struct Subscribed {
    /// The daemon's events.
    pub(crate) events: Vec<Wanted>,
    /// Those for this plugin alone, by their names in [`official::EVENTS`].
    pub(crate) official: Vec<&'static str>,
}

pub(crate) struct Gate {
    grant: Arc<Grant>,
    /// What the plugin runs as.
    kind: PluginKind,
    host: Arc<dyn Host>,
    limiter: Mutex<Limiter>,
}

struct HostService {
    name: &'static str,
    needs: Option<Service>,
    bucket: Bucket,
}

fn host_service(api: &str) -> Option<HostService> {
    let (name, needs, bucket) = match api {
        host::HTTP_FETCH => (host::HTTP_FETCH, Some(Service::Network), Bucket::Http),
        host::NOTIFY_SEND => (host::NOTIFY_SEND, Some(Service::Notify), Bucket::Notify),
        host::UI_OPEN => (host::UI_OPEN, Some(Service::Ui), Bucket::UiOpen),
        host::UI_POST_MESSAGE => (host::UI_POST_MESSAGE, Some(Service::Ui), Bucket::UiMessage),
        host::UI_THEME | host::UI_LOCALE => {
            let name = host::SERVICES.iter().find(|name| **name == api)?;
            (*name, None, Bucket::Method(RateGroup::Read))
        }
        _ => {
            let name = host::SERVICES
                .iter()
                .find(|name| **name == api && name.starts_with("storage."))?;
            (*name, Some(Service::Storage), Bucket::Storage)
        }
    };
    Some(HostService {
        name,
        needs,
        bucket,
    })
}

fn scope_name(scope: Scope) -> String {
    serde_json::to_value(scope)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn not_granted(what: &str) -> ApiError {
    ApiError::denied(format!("this plugin was not granted {what}"))
}

fn closed_to_plugins(name: &str) -> ApiError {
    ApiError::denied(format!("{name} is not open to plugins"))
}

fn not_here(name: &str) -> ApiError {
    ApiError::unavailable(format!(
        "{name} is not available to plugins in this version"
    ))
}

impl Gate {
    pub(crate) fn new(grant: Arc<Grant>, kind: PluginKind, host: Arc<dyn Host>) -> Self {
        let limiter = Mutex::new(Limiter::new(grant.tier()));
        Self {
            grant,
            kind,
            host,
            limiter,
        }
    }

    pub(crate) fn grant(&self) -> &Grant {
        &self.grant
    }

    fn take(&self, bucket: Bucket, account: Option<InstanceId>) -> Result<(), ApiError> {
        self.limiter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(bucket, account, Instant::now())
            .map_err(ApiError::rate_limited)
    }

    /// The call under way, which the gate counted once, does as much as `many` calls of `group`
    /// would (`crew.batch`): the rest count now. Invalid when so many never fit at once.
    pub(crate) fn take_as_many(&self, group: RateGroup, many: usize) -> Result<(), ApiError> {
        let bucket = Bucket::Method(group);
        let mut limiter = self.limiter.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(most) = limiter.most(bucket)
            && many > most
        {
            return Err(ApiError::invalid(format!(
                "at most {most} at once: the rest in calls of their own"
            ))
            .with_param("reason", "too_many"));
        }
        match limiter.take_many(bucket, None, many.saturating_sub(1), Instant::now()) {
            Ok(()) => Ok(()),
            Err(Some(wait)) => Err(ApiError::rate_limited(wait)),
            Err(None) => {
                Err(ApiError::invalid("too many at once").with_param("reason", "too_many"))
            }
        }
    }

    pub(crate) async fn check_call(&self, call: &Call) -> Result<Cleared, ApiError> {
        let api = call.api.as_str();
        if api.starts_with(OFFICIAL_PREFIX) {
            let name = self.check_official(api, official::CALLS)?;
            if call.account.is_some() {
                return Err(ApiError::invalid(format!("{api} is not about an account")));
            }
            return Ok(Cleared::Official {
                name,
                params: call.params.clone(),
            });
        }
        if let Some(service) = host_service(api) {
            if call.account.is_some() {
                return Err(ApiError::invalid(format!("{api} is not about an account")));
            }
            if let Some(needed) = service.needs
                && !self.grant.has(needed)
            {
                return Err(not_granted(&format!("{needed:?}").to_lowercase()));
            }
            self.take(service.bucket, None)?;
            return Ok(Cleared::Service {
                name: service.name,
                params: call.params.clone(),
            });
        }
        if host::HOST_PREFIXES
            .iter()
            .any(|prefix| api.starts_with(prefix))
        {
            return Err(ApiError::unavailable(format!(
                "{api} is not a call: logs, events and exports have frames of their own"
            )));
        }
        let Some(exposed) = plugin_api::by_api(api) else {
            let never = NEVER_PREFIXES.iter().any(|prefix| api.starts_with(prefix))
                || plugin_api::by_method(api)
                    .is_some_and(|method| method.exposure == Exposure::Never);
            return Err(if never {
                closed_to_plugins(api)
            } else {
                ApiError::unavailable(format!("there is no method {api}"))
            });
        };
        let Some((target, check)) = registry::method(api) else {
            return Err(not_here(api));
        };
        if exposed.stream {
            return Err(not_here(api));
        }
        let (Some(scope), Some(group)) = (exposed.exposure.scope(), exposed.exposure.rate_group())
        else {
            return Err(closed_to_plugins(api));
        };
        if !self.grant.has_scope(scope) {
            return Err(not_granted(&scope_name(scope)));
        }
        let (params, account) = self.bind(target, call).await?;
        self.take(Bucket::Method(group), account)?;
        Ok(Cleared::Method {
            exposed,
            params,
            check,
        })
    }

    /// The name `rows` has for `asked`, if this plugin may use it. Official plugins have no
    /// limits, so nothing is counted.
    fn check_official(
        &self,
        asked: &str,
        rows: &'static [official::Row],
    ) -> Result<&'static str, ApiError> {
        let is_for_it = self.kind == PluginKind::Native && self.grant.tier() == Tier::Official;
        let row = rows.iter().find(|(name, _)| *name == asked);
        let Some((name, permission)) = row.filter(|_| is_for_it) else {
            return Err(not_here(asked));
        };
        if !self.grant.reserved().any(|held| held == *permission) {
            return Err(not_granted(permission));
        }
        if self.grant.is_account_level() {
            return Err(ApiError::denied(format!(
                "{name} is only for plugins of the whole app"
            )));
        }
        Ok(name)
    }

    /// Finds the account the call is about and checks that the plugin may act for it; the
    /// parameters then name it by id, so the method acts on the account that was checked.
    async fn bind(
        &self,
        target: Target,
        call: &Call,
    ) -> Result<(Value, Option<InstanceId>), ApiError> {
        let account_level = self.grant.is_account_level();
        if let Target::Inner(outer, field) = target {
            return self.bind_inner(outer, field, call).await;
        }
        let (field, required) = match target {
            Target::Neutral => (None, false),
            Target::Inner(..) => unreachable!("bound above"),
            Target::App if account_level => {
                return Err(ApiError::denied(
                    "only plugins of the whole app may call this method",
                ));
            }
            Target::App => (None, false),
            Target::Account(field) => (Some(field), true),
            Target::MaybeAccount(field) => (Some(field), false),
        };
        let mut params = call.params.clone();
        let reference = match field.map(|field| (field, params.get(field))) {
            Some((_, Some(Value::String(reference)))) => Some(reference.clone()),
            Some((_, None | Some(Value::Null))) if !required => None,
            Some((field, _)) => {
                return Err(ApiError::invalid(format!("`{field}` must name an account")));
            }
            None => None,
        };
        let account = match (field, reference) {
            (Some(field), Some(reference)) => {
                let account = self.find(&reference).await?;
                if let Some(slot) = params.get_mut(field) {
                    *slot = Value::String(account.to_string());
                }
                Some(account)
            }
            _ if account_level && field.is_some() => {
                return Err(ApiError::denied(
                    "plugins of accounts must name one of their accounts",
                ));
            }
            _ => None,
        };
        if let Some(claimed) = &call.account {
            let Some(account) = account else {
                return Err(ApiError::invalid("this method is not about one account"));
            };
            if self.find(claimed).await? != account {
                return Err(ApiError::invalid(
                    "`account` names another account than the parameters",
                ));
            }
        }
        Ok((params, account))
    }

    /// [`Self::bind`] for an account named inside a parameter: `chat.instance`, required.
    async fn bind_inner(
        &self,
        outer: &str,
        field: &str,
        call: &Call,
    ) -> Result<(Value, Option<InstanceId>), ApiError> {
        let mut params = call.params.clone();
        let Some(Value::String(reference)) = params.get(outer).and_then(|inner| inner.get(field))
        else {
            return Err(ApiError::invalid(format!(
                "`{outer}.{field}` must name an account"
            )));
        };
        let account = self.find(&reference.clone()).await?;
        if let Some(slot) = params.get_mut(outer).and_then(|inner| inner.get_mut(field)) {
            *slot = Value::String(account.to_string());
        }
        if let Some(claimed) = &call.account
            && self.find(claimed).await? != account
        {
            return Err(ApiError::invalid(
                "`account` names another account than the parameters",
            ));
        }
        Ok((params, Some(account)))
    }

    /// The account `reference` names, if the plugin may act for it.
    async fn find(&self, reference: &str) -> Result<InstanceId, ApiError> {
        let account = self
            .host
            .account(reference)
            .await
            .map_err(errors::from_daemon)?;
        if self.grant.is_account_level() && !self.grant.may_act_for(account) {
            return Err(ApiError::denied(
                "this plugin is not attached to that account",
            ));
        }
        Ok(account)
    }

    /// The events `names` lists, if the plugin may hear them all; else why not, with the first
    /// name it may not hear when the list itself is fine.
    pub(crate) fn check_subscribe<'a>(
        &self,
        names: &'a [String],
    ) -> Result<Subscribed, (ApiError, Option<&'a str>)> {
        if names.is_empty() || names.len() > MAX_EVENT_NAMES {
            let error = ApiError::invalid(format!(
                "a subscription names 1 to {MAX_EVENT_NAMES} events"
            ));
            return Err((error, None));
        }
        let mut subscribed = Subscribed::default();
        for name in names {
            let refused = |error| (error, Some(name.as_str()));
            if name.starts_with(OFFICIAL_PREFIX) {
                let one = self
                    .check_official(name, official::EVENTS)
                    .map_err(refused)?;
                if !subscribed.official.contains(&one) {
                    subscribed.official.push(one);
                }
            } else {
                let one = self.check_event(name).map_err(refused)?;
                if !subscribed.events.contains(&one) {
                    subscribed.events.push(one);
                }
            }
        }
        Ok(subscribed)
    }

    fn check_event(&self, name: &str) -> Result<Wanted, ApiError> {
        let Some(entry) = plugin_api::event_by_api(name) else {
            let never = NEVER_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
                || plugin_api::exposed_events()
                    .iter()
                    .any(|entry| entry.event == name && entry.exposure == EventExposure::Never);
            return Err(if never {
                closed_to_plugins(name)
            } else {
                ApiError::unavailable(format!("there is no event {name}"))
            });
        };
        let (Some(api), Some(scope)) = (entry.exposure.api(), entry.exposure.scope()) else {
            return Err(closed_to_plugins(name));
        };
        let Some(target) = registry::event(api) else {
            return Err(not_here(name));
        };
        if !self.grant.has_scope(scope) {
            return Err(not_granted(&scope_name(scope)));
        }
        if target == EventTarget::App && self.grant.is_account_level() {
            return Err(ApiError::denied(format!(
                "{name} is not about one account; plugins of accounts do not hear it"
            )));
        }
        Ok(Wanted { api, target })
    }
}
