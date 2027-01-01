//! The Live Activity as the subsystem's task drives it: any change of
//! the conversations, 協作, the notifications or the phones makes it look at what works, at
//! most once a second; the pace decides whether anything goes; each iPhone's summary is built in
//! its language, sealed with its key and posted for all of one audience in one submission. What
//! came to need the person last, or that nothing does any more, is asked to be shown at once; a
//! notification that waits for it is asked to ring there (`actor/alerts.rs`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::ChatRef;
use cm_remote::DeviceId;
use cm_remote::api::{KnownProviders, PhoneCapability, SeenDigest};
use cm_remote::live::{LiveKey, LivePhase, LiveSummary};
use tokio::time::Instant;

use super::push::subject_of;
use super::push_prefs::prefs_of;
use super::{Actor, Internal};
use crate::remote::api::Chats;
use crate::remote::list::words::Language;
use crate::remote::live::build::{PhoneView, summarize};
use crate::remote::live::inputs::{LiveInputs, Sources, Top, complete, gather, prepare};
use crate::remote::live::pace::{News, Said, Step};
use crate::remote::live::send::{
    Hurry, LiveAnswer, LivePhone, LiveRefusal, LiveSubmission, MAX_LIVE_PHONES,
};
use crate::remote::live::stretch::Stretch;
use crate::remote::live::track::ToldTop;
use crate::remote::live::{Audience, TAKEN_FOR, UNSUPPORTED_FOR};
use crate::remote::push::collapse;
use crate::remote::push::crew::Subject;
use crate::remote::secrets::PhoneId;

/// The platform of the phones that have a Live Activity.
pub(super) const IOS: &str = "ios";

/// What summaries say, and the conversations among it that are read first.
type Prepared = (LiveInputs, Vec<Option<ChatRef>>);

/// The same for the phones that know fewer agents, where that is less.
type PreparedLess = BTreeMap<KnownProviders, Prepared>;

/// One iPhone the summaries go to.
struct Target {
    phone: PhoneId,
    device: DeviceId,
    key: LiveKey,
    view: PhoneView,
}

impl Target {
    /// What the phone is told needs the person first, by the notification under its `tag`.
    fn told(&self, top: &Top, tag: Option<&String>) -> ToldTop {
        let notified = tag.and_then(|tag| self.view.cards.get(tag));
        ToldTop {
            top: top.clone(),
            notified: notified.map(SeenDigest::of),
        }
    }
}

/// What summaries to send say, and when that was looked at.
pub(crate) struct Looked {
    inputs: LiveInputs,
    said: Said,
    /// Whether they go though they say nothing new.
    always: bool,
    at: Instant,
}

/// One phone's part of a submission; `alert` is the tag of what its Live Activity is to ring for.
struct Part {
    phone: LivePhone,
    alert: Option<(PhoneId, String)>,
}

impl Actor {
    /// Whether summaries may go at all: phone remote control on, signed in and paired.
    pub(super) fn may_send_live(&self) -> bool {
        self.is_enabled && self.member.is_signed_in() && self.pairings().is_some()
    }

    /// Something that may change a summary happened.
    pub(super) fn poke_live(&mut self) {
        self.live.poke(Instant::now());
    }

    /// A phone's preferences or key changed: its summary goes at once.
    pub(super) fn force_live(&mut self) {
        self.live.force(Instant::now());
    }

    pub(super) fn live_deadline(&self) -> Option<Instant> {
        self.may_send_live()
            .then(|| self.live.next_deadline())
            .flatten()
    }

    pub(super) fn tick_live(&mut self, now: Instant) {
        if !self.may_send_live() {
            return;
        }
        for audience in Audience::ALL {
            if self.live.is_due(audience, now) {
                self.look_live(audience, now, false);
            }
        }
    }

    /// The phone is no longer paired: the server drops this computer's summary for it at once.
    pub(super) fn live_removed(&mut self, phone: PhoneId, device: DeviceId, platform: &str) {
        self.live.forget(phone);
        if platform == IOS {
            self.live.removed(device, Instant::now());
        }
    }

    /// Looks at what works and sends what is due of it; whatever is due where a notification
    /// `waits` for the phones to be alerted.
    pub(super) fn look_live(&mut self, audience: Audience, now: Instant, waits: bool) {
        self.live.track_mut(audience).looked(now);
        let targets = self.live_targets(audience);
        match audience {
            Audience::Usual => self.send_live_removals(now),
            Audience::Quick => {
                self.live.has_quick(!targets.is_empty());
                if targets.is_empty() {
                    return;
                }
            }
        }
        let track = self.live.track_mut(audience);
        if targets
            .iter()
            .any(|target| !track.sent.contains_key(&target.phone))
        {
            track.pace.force();
        }
        let Some(pairings) = self.pairings() else {
            return;
        };
        let salt = zeroize::Zeroizing::new(pairings.collapse_salt.to_vec());
        let computer = pairings.computer_id;
        let chat_tag =
            |chat: &ChatRef| Some(collapse::collapse_tag(&salt, &computer, &subject_of(chat)));
        let crew_tag =
            |subject: &Subject| Some(collapse::collapse_tag(&salt, &computer, &subject.id()));
        let mut languages: Vec<Language> = Vec::new();
        for target in &targets {
            if !languages.contains(&target.view.language) {
                languages.push(target.view.language);
            }
        }
        let crew = self.shared.crews.view().ok();
        let accounts = self.shared.machine.known().unwrap_or_default();
        let sources = Sources {
            entries: &self.pushes.entries,
            desk: self.desk.as_ref(),
            crew: crew.as_ref(),
            titles: self.shared.lists.titles(),
            machine: self.shared.machine.as_ref(),
            languages: &languages,
            chat_tag: &chat_tag,
            crew_tag: &crew_tag,
            known: KnownProviders::ALL,
            policy: &self.pushes.policy,
            crew_policy: &self.pushes.crew,
            audience,
        };
        let may_hurry = self.live.may_hurry(now);
        let track = match audience {
            Audience::Usual => &mut self.live.usual,
            Audience::Quick => &mut self.live.quick,
        };
        let mut stretch = std::mem::take(&mut track.stretch);
        // Until there was an account some do not hear of, one phone was told what any other was.
        let mut before = std::mem::take(&mut track.stretches_less);
        let mut stretches_less: BTreeMap<_, _> = KnownProviders::FEWER
            .into_iter()
            .filter(|known| accounts.iter().any(|account| !account.is_told_to(*known)))
            .map(|known| {
                let stretch = before.remove(&known).unwrap_or_else(|| stretch.clone());
                (known, stretch)
            })
            .collect();
        let wall = wall_seconds();
        let ranked = gather(&sources, &mut stretch, now, wall);
        let ranked_less: BTreeMap<_, _> = stretches_less
            .iter_mut()
            .map(|(&known, stretch)| {
                let sources = Sources { known, ..sources };
                (known, gather(&sources, stretch, now, wall))
            })
            .collect();
        let said = Said {
            active: !ranked.is_empty(),
            urgent: ranked.iter().any(|item| item.is_you),
        };
        let mut news = None;
        for target in &targets {
            let ranked = ranked_less.get(&target.view.known).unwrap_or(&ranked);
            let top = ranked.first().and_then(|item| item.top.as_ref());
            let top = top.map(|top| target.told(top, sources.tag(&top.asker).as_ref()));
            match track.news(target.phone, top.as_ref(), |told| {
                sources.still_stands(told)
            }) {
                Some(News::Went) => news = Some(News::Went),
                came => news = news.or(came),
            }
        }
        if news.is_some() && !may_hurry {
            track.pace.changed();
            news = None;
        }
        // An older phone is told that nothing needs the person along with that all is done.
        let has_ended = !said.active && audience == Audience::Usual;
        let step = track
            .pace
            .decide(now, said.active, news.filter(|_| !has_ended));
        let step = match step {
            Step::Wait if waits && said.active => Step::Build {
                always: false,
                is_grace: false,
            },
            step => step,
        };
        let prepared = match step {
            Step::Build {
                always,
                is_grace: false,
            } => {
                let name = crate::remote::computer_name(&self.shared.machine.name());
                let less: PreparedLess = ranked_less
                    .into_iter()
                    .filter(|(known, _)| targets.iter().any(|target| target.view.known == *known))
                    .map(|(known, ranked)| {
                        let sources = Sources { known, ..sources };
                        let stretch = &stretches_less[&known];
                        (known, prepare(ranked, &sources, stretch, &name))
                    })
                    .collect();
                Some((prepare(ranked, &sources, &stretch, &name), less, always))
            }
            _ => None,
        };
        track.stretch = stretch;
        track.stretches_less = stretches_less;
        match (step, prepared) {
            (Step::Done, _) => self.say_live_to(audience, LivePhase::Done, now),
            (
                Step::Build {
                    always,
                    is_grace: true,
                },
                _,
            ) => {
                let mut said = Said {
                    active: true,
                    urgent: track.pace.said().urgent,
                };
                let mut last = track.last.take();
                if audience == Audience::Quick && news == Some(News::Went) {
                    said.urgent = false;
                    last = last.map(LiveInputs::without_needs);
                }
                match last {
                    Some(inputs) => {
                        let looked = Looked {
                            inputs,
                            said,
                            always,
                            at: now,
                        };
                        self.send_live(audience, &looked, now);
                        self.live.track_mut(audience).last = Some(looked.inputs);
                    }
                    // Nothing built to say again: as if it went, so that the grace runs out.
                    None => track.pace.sent(now, said),
                }
            }
            (_, Some((all, less, always))) => self.read_live(audience, all, less, said, always),
            _ => {}
        }
    }

    /// Reads where the listed conversations stand, then sends.
    fn read_live(
        &mut self,
        audience: Audience,
        all: Prepared,
        less: PreparedLess,
        said: Said,
        always: bool,
    ) {
        self.live.track_mut(audience).reading();
        let at = Instant::now();
        let chats = Arc::clone(&self.shared.chats);
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let mut inputs = read(chats.as_ref(), all).await;
            for (known, less) in less {
                let less = read(chats.as_ref(), less).await;
                inputs.less.insert(known, less);
            }
            let looked = Box::new(Looked {
                inputs,
                said,
                always,
                at,
            });
            let _ = internal.send(Internal::LiveRead { audience, looked });
        });
    }

    pub(super) fn on_live_read(&mut self, audience: Audience, looked: Looked) {
        if self.may_send_live() {
            let now = Instant::now();
            self.send_live(audience, &looked, now);
            let track = self.live.track_mut(audience);
            track.read_again(&looked.inputs, now);
            track.last = Some(looked.inputs);
        }
        self.live.track_mut(audience).read();
        self.ask_alerts();
    }

    /// Says `phase`, with nothing at work, if anything was said to be: the computer is done,
    /// going to sleep, or phone remote control is being turned off.
    pub(super) fn say_live(&mut self, phase: LivePhase) {
        for audience in Audience::ALL {
            self.say_live_to(audience, phase, Instant::now());
        }
    }

    fn say_live_to(&mut self, audience: Audience, phase: LivePhase, now: Instant) {
        let track = self.live.track(audience);
        if !self.may_send_live() || !track.pace.said().active {
            return;
        }
        let name = crate::remote::computer_name(&self.shared.machine.name());
        let quiet = |stretch: &Stretch| LiveInputs::quiet(phase, &name, stretch);
        let mut inputs = quiet(&track.stretch);
        let less = track.stretches_less.iter();
        inputs.less = less
            .map(|(known, stretch)| (*known, quiet(stretch)))
            .collect();
        let looked = Looked {
            inputs,
            said: Said::default(),
            always: true,
            at: now,
        };
        self.send_live(audience, &looked, now);
        self.live.track_mut(audience).last = None;
    }

    fn send_live(&mut self, audience: Audience, looked: &Looked, now: Instant) {
        let Some(computer) = self.pairings().map(|pairings| pairings.computer_id) else {
            return;
        };
        let Looked { inputs, said, .. } = looked;
        let targets = self.live_targets(audience);
        let summaries: HashMap<PhoneId, LiveSummary> = targets
            .iter()
            .map(|target| (target.phone, summarize(inputs, &target.view)))
            .collect();
        // What waits for its phone to be alerted, where it is what the phone is told of first.
        let mut alerts: HashMap<PhoneId, String> = HashMap::new();
        let mut news: Vec<PhoneId> = Vec::new();
        for target in &targets {
            let need = inputs.told_to(target.view.known).top();
            if let Some(need) = need
                && let Some(tag) = &need.tag
                && self
                    .live
                    .alerts
                    .is_unasked(target.phone, tag, need.about.as_str())
            {
                alerts.insert(target.phone, tag.clone());
            }
            let top = need.map(|need| target.told(&need.top, need.tag.as_ref()));
            if self.live.track_mut(audience).tell(target.phone, top) {
                news.push(target.phone);
            }
        }
        let track = self.live.track_mut(audience);
        if !looked.always && alerts.is_empty() && summaries == track.sent {
            track.pace.unchanged();
            self.pass_over(audience, looked.at);
            return;
        }
        let knows_hurry = self.live.knows_hurry;
        let wall = wall_seconds();
        // Phones that do not hear of every account go on their own: the server ends an activity
        // once nothing works that its phone is told of.
        let mut submissions = BTreeMap::from([(None, (*said, Vec::new()))]);
        for (known, less) in &inputs.less {
            submissions.insert(Some(*known), (less.said(), Vec::new()));
        }
        for target in &targets {
            let Some(summary) = summaries.get(&target.phone) else {
                continue;
            };
            // What works is of an account this phone does not hear of: that nothing does it is
            // told once, and no activity is begun to say so.
            let was_quiet = match self.live.track(audience).sent.get(&target.phone) {
                Some(sent) => sent.p != LivePhase::Run,
                None => said.active,
            };
            if summary.p != LivePhase::Run && was_quiet {
                continue;
            }
            let mut sealed = summary.clone();
            sealed.t = wall;
            let less = Some(target.view.known).filter(|known| inputs.less.contains_key(known));
            let Some((_, told)) = submissions.get_mut(&less) else {
                continue;
            };
            let alert = alerts.remove(&target.phone);
            let hurry = match &alert {
                Some(_) => Some(Hurry::Alert),
                None => news.contains(&target.phone).then_some(Hurry::Now),
            };
            match target.key.seal(computer, &sealed) {
                Ok(state) => told.push(Part {
                    phone: LivePhone::new(
                        target.device,
                        Some(state),
                        hurry.filter(|_| knows_hurry),
                    ),
                    alert: alert.map(|tag| (target.phone, tag)),
                }),
                Err(error) => tracing::warn!(%error, "a live activity summary could not be sealed"),
            }
        }
        let track = self.live.track_mut(audience);
        track.sent = summaries;
        track.pace.sent(now, *said);
        for (said, phones) in submissions.into_values() {
            self.submit_live(Some(audience), said, phones, now);
        }
        self.pass_over(audience, looked.at);
    }

    fn send_live_removals(&mut self, now: Instant) {
        let removed = std::mem::take(&mut self.live.removed);
        if removed.is_empty() {
            return;
        }
        let parts = removed
            .into_iter()
            .map(|device| Part {
                phone: LivePhone::new(device, None, None),
                alert: None,
            })
            .collect();
        let said = self.live.track(Audience::Usual).pace.said();
        self.submit_live(None, said, parts, now);
    }

    /// Hands the server `parts`, of summaries for `audience` or of phones removed.
    fn submit_live(
        &mut self,
        audience: Option<Audience>,
        said: Said,
        parts: Vec<Part>,
        now: Instant,
    ) {
        let Some(computer) = self.pairings().map(|pairings| pairings.computer_id) else {
            return;
        };
        let mut parts = parts.into_iter().peekable();
        while parts.peek().is_some() {
            let seq = self.live.next_seq(now, wall_millis());
            let mut phones = Vec::new();
            for part in parts.by_ref().take(MAX_LIVE_PHONES) {
                if let Some((phone, tag)) = &part.alert {
                    self.live.alerts.asked(*phone, tag, seq, now);
                }
                phones.push(part.phone);
            }
            let submission = LiveSubmission::new(computer, seq, said, phones);
            let is_hurried = submission.is_hurried();
            tracing::debug!(
                phones = submission.phones.len(),
                bytes = submission.state_bytes(),
                active = said.active,
                urgent = said.urgent,
                is_hurried,
                "live activity summaries go out"
            );
            let server = Arc::clone(&self.server);
            let internal = self.internal.clone();
            tokio::spawn(async move {
                let result = server.live(submission).await;
                let _ = internal.send(Internal::LiveSent {
                    hurried: audience.filter(|_| is_hurried),
                    seq,
                    result,
                });
            });
        }
    }

    /// The server answered the submission `seq`; `hurried` is the audience of one that asked for
    /// a phone to be hurried.
    pub(super) fn on_live_sent(
        &mut self,
        hurried: Option<Audience>,
        seq: u64,
        result: Result<LiveAnswer, LiveRefusal>,
    ) {
        let now = Instant::now();
        let mut alerted = HashSet::new();
        match result {
            Ok(answer) => {
                self.live.knows_hurry = answer.hurry;
                alerted = self.alerted_by(&answer);
                let not_found = answer
                    .phones
                    .iter()
                    .filter(|phone| phone.result == "notFound")
                    .count();
                if not_found > 0 {
                    tracing::info!(
                        not_found,
                        "the server does not know phones a live activity summary was for"
                    );
                }
            }
            Err(refusal) => self.on_live_refused(hurried, refusal, now),
        }
        self.on_alerts_answered(seq, &alerted, now);
    }

    fn on_live_refused(&mut self, hurried: Option<Audience>, refusal: LiveRefusal, now: Instant) {
        tracing::info!(
            code = refusal.code(),
            "the server did not take the live activity summaries"
        );
        *self.live.refused.entry(refusal.code()).or_default() += 1;
        let wait = match (refusal, hurried) {
            (LiveRefusal::Invalid, Some(audience)) => {
                // It went back to a version that takes no such field: the same without it.
                self.live.knows_hurry = false;
                self.live.track_mut(audience).force(now);
                return;
            }
            (LiveRefusal::Unsupported, _) => UNSUPPORTED_FOR,
            (LiveRefusal::Off(wait) | LiveRefusal::RateLimited(wait), _) => wait,
            (LiveRefusal::ComputerIdTaken, _) => TAKEN_FOR,
            (LiveRefusal::Invalid | LiveRefusal::Other, _) => return,
        };
        self.live.block(now + wait.max(Duration::from_secs(1)));
    }

    /// The paired iPhones of `audience` that may view, each as it is told.
    fn live_targets(&self, audience: Audience) -> Vec<Target> {
        let Some(pairings) = self.pairings() else {
            return Vec::new();
        };
        self.rows
            .iter()
            .filter(|(phone, row)| {
                row.platform == IOS && self.is_quick(**phone) == (audience == Audience::Quick)
            })
            .filter_map(|(phone, row)| {
                let keys = pairings.phones.get(phone)?;
                let capabilities = self.capabilities(*phone);
                if !capabilities.contains(PhoneCapability::View) {
                    return None;
                }
                let prefs = self
                    .shared
                    .notes
                    .prefs(*phone)
                    .unwrap_or_else(|| prefs_of(row));
                Some(Target {
                    phone: *phone,
                    device: keys.device,
                    key: LiveKey::derive(keys.push.current()),
                    view: PhoneView {
                        language: Language::of(Some(&prefs.language)),
                        is_detailed: prefs.is_detailed,
                        known: self.known(*phone),
                        capabilities,
                        cards: self.live.cards.of(*phone),
                    },
                })
            })
            .collect()
    }
}

/// `inputs` with where its conversations stand.
async fn read(chats: &dyn Chats, (mut inputs, reads): Prepared) -> LiveInputs {
    let mut states = Vec::with_capacity(reads.len());
    for chat in reads {
        states.push(match chat {
            Some(chat) => chats.current(&chat).await,
            None => None,
        });
    }
    complete(&mut inputs, &states);
    inputs
}

fn wall_seconds() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_second()).unwrap_or_default()
}

fn wall_millis() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or_default()
}
