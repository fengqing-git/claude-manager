//! The way to a saved proxy: the other saved proxies its connections go through first
//! (`docs/proxies.md`). Works on a list of records alone and reads nothing.

use std::collections::BTreeSet;

use cm_model::{Proxy, ProxyId};
use cm_proto::{ApiError, ErrorCode};
use cm_proxy_link::MAX_SERVERS;

/// Saved proxies in front of a proxy, at most.
pub(crate) const MAX_FRONTS: usize = 4;

/// Why there is no way to a proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteError {
    /// It comes back to a proxy it already goes through.
    Loop,
    /// It goes through more than [`MAX_FRONTS`].
    TooMany,
    /// One it goes through is not in the list.
    Missing,
}

impl RouteError {
    /// As an answer about the proxy named `proxy`, whose route it is.
    pub(crate) fn api(self, proxy: &str) -> ApiError {
        match self {
            Self::Loop => refused("loop", "the proxy would go through itself", proxy),
            Self::TooMany => refused(
                "too_many",
                format!("a proxy goes through at most {MAX_FRONTS} others"),
                proxy,
            )
            .with_param("limit", MAX_FRONTS),
            Self::Missing => crate::proxy_upstream::front_unclear(proxy),
        }
    }
}

/// `proxy` can't go through the one chosen for it, for `reason`.
fn refused(reason: &str, message: impl Into<String>, proxy: &str) -> ApiError {
    ApiError::new(ErrorCode::ProxyFrontInvalid, message)
        .with_param("reason", reason)
        .with_param("proxy", proxy)
}

/// The route of `proxy` has more than [`MAX_SERVERS`], front nodes pasted with a proxy included.
pub(crate) fn too_many_servers(proxy: &str) -> ApiError {
    refused(
        "servers",
        format!("a proxy's connections pass at most {MAX_SERVERS} servers"),
        proxy,
    )
    .with_param("limit", MAX_SERVERS)
}

/// `proxy` is reached over UDP, which other proxies may not carry.
pub(crate) fn over_udp(proxy: &str) -> ApiError {
    refused(
        "udp",
        "a proxy that is reached over UDP can't go through another one",
        proxy,
    )
}

/// The proxies `proxy` goes through, the one it goes through directly first.
pub(crate) fn fronts<'a>(proxy: &Proxy, all: &'a [Proxy]) -> Result<Vec<&'a Proxy>, RouteError> {
    through(proxy.front_id, Some(proxy.id), all)
}

/// The same for a proxy that is not saved: `front` is the one it goes through directly, `id`
/// its own, if it has one.
pub(crate) fn through(
    front: Option<ProxyId>,
    id: Option<ProxyId>,
    all: &[Proxy],
) -> Result<Vec<&Proxy>, RouteError> {
    let mut seen = BTreeSet::from_iter(id);
    let mut fronts = Vec::new();
    let mut next = front;
    while let Some(id) = next {
        if !seen.insert(id) {
            return Err(RouteError::Loop);
        }
        let front = all
            .iter()
            .find(|proxy| proxy.id == id)
            .ok_or(RouteError::Missing)?;
        fronts.push(front);
        next = front.front_id;
    }
    // Only now, so that a long loop is still called a loop.
    if fronts.len() > MAX_FRONTS {
        return Err(RouteError::TooMany);
    }
    Ok(fronts)
}

/// `id` and every proxy whose route goes through it.
pub(crate) fn behind(id: ProxyId, all: &[Proxy]) -> BTreeSet<ProxyId> {
    let mut found = BTreeSet::from([id]);
    loop {
        let known = found.len();
        for proxy in all {
            if proxy.front_id.is_some_and(|front| found.contains(&front)) {
                found.insert(proxy.id);
            }
        }
        if found.len() == known {
            return found;
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{Host, ProxyName, ProxyProtocol};
    use jiff::Timestamp;

    use super::*;

    fn proxy(name: &str, front: Option<&Proxy>) -> Proxy {
        Proxy {
            id: ProxyId::generate(),
            name: ProxyName::parse(name).unwrap(),
            host: Host::parse("proxy.example.com").unwrap(),
            port: std::num::NonZeroU16::new(1080).unwrap(),
            has_credentials: false,
            protocol: ProxyProtocol::Socks5,
            detail: None,
            front_id: front.map(|front| front.id),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    /// `count` proxies, each going through the one before it.
    fn chain(count: usize) -> Vec<Proxy> {
        let mut all: Vec<Proxy> = Vec::new();
        for index in 0..count {
            let next = proxy(&format!("p{index}"), all.last());
            all.push(next);
        }
        all
    }

    fn names(route: &[&Proxy]) -> Vec<String> {
        route
            .iter()
            .map(|proxy| proxy.name.as_str().to_owned())
            .collect()
    }

    #[test]
    fn a_route_lists_the_nearest_proxy_first() {
        let all = chain(3);
        assert!(fronts(&all[0], &all).unwrap().is_empty());
        assert_eq!(names(&fronts(&all[2], &all).unwrap()), ["p1", "p0"]);
        let draft = through(Some(all[2].id), None, &all).unwrap();
        assert_eq!(names(&draft), ["p2", "p1", "p0"]);
        assert!(through(None, None, &all).unwrap().is_empty());
    }

    #[test]
    fn a_route_never_comes_back_to_itself() {
        let mut all = chain(3);
        all[0].front_id = Some(all[2].id);
        for proxy in &all {
            assert_eq!(fronts(proxy, &all).unwrap_err(), RouteError::Loop);
        }
        // One outside the loop that leads into it, and a draft of one in it.
        let outside = proxy("outside", Some(&all[1]));
        assert_eq!(fronts(&outside, &all).unwrap_err(), RouteError::Loop);
        let all = chain(3);
        let draft = through(Some(all[2].id), Some(all[0].id), &all);
        assert_eq!(draft.unwrap_err(), RouteError::Loop);

        let mut own = chain(1);
        own[0].front_id = Some(own[0].id);
        assert_eq!(fronts(&own[0], &own).unwrap_err(), RouteError::Loop);

        let mut long = chain(MAX_FRONTS + 4);
        long[0].front_id = long.last().map(|last| last.id);
        assert_eq!(fronts(&long[1], &long).unwrap_err(), RouteError::Loop);
    }

    #[test]
    fn a_route_goes_through_four_others_at_most() {
        let all = chain(MAX_FRONTS + 1);
        assert_eq!(fronts(&all[MAX_FRONTS], &all).unwrap().len(), MAX_FRONTS);
        let all = chain(MAX_FRONTS + 2);
        let error = fronts(&all[MAX_FRONTS + 1], &all).unwrap_err();
        assert_eq!(error, RouteError::TooMany);
        let error = error.api("Static");
        assert_eq!(error.code, ErrorCode::ProxyFrontInvalid);
        assert_eq!(error.param("reason"), Some("too_many"));
        assert_eq!(error.param("limit"), Some("4"));
        assert_eq!(error.param("proxy"), Some("Static"));
    }

    #[test]
    fn a_route_whose_front_is_gone_is_no_direct_one() {
        let all = chain(2);
        let error = fronts(&all[1], &all[1..]).unwrap_err();
        assert_eq!(error, RouteError::Missing);
        assert_eq!(error.api("Static").code, ErrorCode::ProxyLinkInvalid);
    }

    #[test]
    fn a_change_reaches_every_proxy_behind_it() {
        let mut all = chain(4);
        all.push(proxy("beside", Some(&all[1])));
        all.push(proxy("alone", None));
        // Whatever their order in the list.
        all.reverse();
        let found = |name: &str| {
            let id = all
                .iter()
                .find(|proxy| proxy.name.as_str() == name)
                .unwrap()
                .id;
            let ids = behind(id, &all);
            let mut names: Vec<_> = all
                .iter()
                .filter(|proxy| ids.contains(&proxy.id))
                .map(|proxy| proxy.name.as_str().to_owned())
                .collect();
            names.sort();
            names
        };
        assert_eq!(found("p0"), ["beside", "p0", "p1", "p2", "p3"]);
        assert_eq!(found("p1"), ["beside", "p1", "p2", "p3"]);
        assert_eq!(found("p3"), ["p3"]);
        assert_eq!(found("alone"), ["alone"]);
        let unknown = ProxyId::generate();
        assert_eq!(behind(unknown, &all), BTreeSet::from([unknown]));

        // A loop, which only a broken database can hold, ends too.
        let mut looping = chain(3);
        looping[0].front_id = Some(looping[2].id);
        assert_eq!(behind(looping[1].id, &looping).len(), 3);
    }
}
