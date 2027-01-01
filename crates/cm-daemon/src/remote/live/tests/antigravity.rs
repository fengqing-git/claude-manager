//! An account with Antigravity alone, and one with Codex alone, beside Claude's: each phone's Live
//! Activity has what works in the accounts it hears of, and ends once nothing does there.

use cm_remote::api::{AccountProvider, ProviderStanding};
use pretty_assertions::assert_eq;

use super::*;
use crate::remote::accounts::NoAccounts;
use crate::remote::crew::NoCrews;
use crate::remote::push::Away;
use crate::remote::relay::frame::server;
use crate::remote::testing::phone::FakePhone;

/// What the server was told last for a phone, active and urgent, and whose what works is there.
type Told = ((bool, bool), LivePhase, Vec<Provider>);

/// Three iPhones of one computer: one from before there was Codex, one that knows it, and one
/// that knows Antigravity too.
struct Three {
    api: Api,
    phones: [FakePhone; 3],
}

impl Three {
    async fn new() -> Self {
        let mut api = connected_at(
            Arc::new(NoAccounts::default()),
            Arc::new(NoCrews::default()),
            Arc::new(Away),
        )
        .await;
        let features: [&[&str]; 3] = [&["crew2"], &["codex"], &["codex", "antigravity"]];
        let mut phones = [2, 3, 4].map(FakePhone::new);
        for (phone, features) in phones.iter_mut().zip(features) {
            let id = api.harness.pair(&mut api.conn, phone).await;
            // Its pairing lasts once it opened a session.
            api.harness.connect(&mut api.conn, phone).await;
            let gone = server::presence(&[(phone.device, false)]);
            api.conn.send(gone).await;
            let features = features.iter().map(|word| (*word).to_owned());
            api.notes.set_features(id, features.collect());
        }
        Self { api, phones }
    }

    /// The conversation of the account with this one alone is in `state` now.
    fn tell(&self, provider: Provider, state: ConversationState) {
        let mut said = entry(state, false);
        said.chat.instance = alone(provider).id;
        said.provider = provider;
        self.api.chats.tell(ChatChange::Listed(Box::new(said)));
    }

    async fn passes(&mut self, seconds: u64) {
        self.api.idle(Duration::from_secs(seconds)).await;
    }

    /// How often each phone was told something.
    fn count(&self) -> [usize; 3] {
        let lives = self.api.lives();
        self.phones.each_ref().map(|phone| {
            let device = phone.device.to_string();
            let phones = lives.iter().flat_map(|submission| &submission.phones);
            phones.filter(|told| told.device == device).count()
        })
    }

    fn told(&self) -> [Told; 3] {
        let lives = self.api.lives();
        self.phones.each_ref().map(|phone| {
            let device = phone.device.to_string();
            let (submission, state) = lives
                .iter()
                .rev()
                .find_map(|submission| {
                    let mut phones = submission.phones.iter();
                    let told = phones.find(|told| told.device == device)?;
                    Some((submission, told.state.as_deref()?))
                })
                .expect("it was told something");
            let key = LiveKey::derive(phone.push_key.as_ref().expect("paired"));
            let computer = ComputerId::parse(&submission.computer_id).unwrap();
            let summary = key.open(computer, state).expect("the phone opens it");
            let mut works: Vec<_> = summary.i.iter().map(|item| item.pv).collect();
            works.sort_by_key(|provider| ALL.iter().position(|one| one == provider));
            ((submission.active, submission.urgent), summary.p, works)
        })
    }
}

const ALL: [Provider; 3] = [Provider::Claude, Provider::Codex, Provider::Antigravity];

fn alone(provider: Provider) -> Account {
    let (byte, codex, providers) = match provider {
        Provider::Codex => (0xb2, Some(CodexStanding::Ready), Vec::new()),
        Provider::Antigravity => {
            let antigravity = AccountProvider {
                provider,
                standing: ProviderStanding::Ready,
            };
            (0xc3, None, vec![antigravity])
        }
        Provider::Claude | Provider::Unknown => return work(),
    };
    Account {
        id: InstanceId::from(uuid::Uuid::from_bytes([byte; 16])),
        has_claude: false,
        codex,
        providers,
        ..work()
    }
}

#[tokio::test(start_paused = true)]
async fn each_phone_hears_only_of_what_works_in_accounts_it_knows() {
    use ConversationState::{Idle, NeedsApproval, Replying};
    use Provider::{Antigravity, Claude, Codex};

    const RUNS: (bool, bool) = (true, false);
    const ASKS: (bool, bool) = (true, true);
    let is_done: Told = ((false, false), LivePhase::Done, Vec::new());

    let mut three = Three::new().await;
    three.api.machine.have(ALL.map(alone).to_vec());
    for provider in ALL {
        three.tell(provider, Replying);
    }
    three.passes(20).await;
    let works = [vec![Claude], vec![Claude, Codex], ALL.to_vec()];
    let runs = works.clone().map(|works| (RUNS, LivePhase::Run, works));
    assert_eq!(three.told(), runs);

    // That Antigravity waits for the person is urgent only where the phone reads of it.
    three.tell(Antigravity, NeedsApproval);
    three.passes(20).await;
    let [claude, codex, _] = runs.clone();
    let asks = (ASKS, LivePhase::Run, ALL.to_vec());
    assert_eq!(three.told(), [claude, codex, asks]);

    three.tell(Claude, Idle);
    three.passes(40).await;
    let codex = (RUNS, LivePhase::Run, vec![Codex]);
    let asks = (ASKS, LivePhase::Run, vec![Codex, Antigravity]);
    assert_eq!(three.told(), [is_done.clone(), codex, asks]);

    // The activity ends with the last that the phone hears of, however long another goes on.
    three.tell(Codex, Idle);
    three.passes(40).await;
    let asks = (ASKS, LivePhase::Run, vec![Antigravity]);
    assert_eq!(three.told(), [is_done.clone(), is_done.clone(), asks]);
    let [claude, codex, newest] = three.count();
    three.passes(25 * 60).await;
    assert_eq!(three.count(), [claude, codex, newest + 2], "its heartbeats");
    three.tell(Antigravity, Idle);
    three.passes(40).await;
    assert_eq!(three.told(), [(); 3].map(|()| is_done.clone()));
    assert_eq!(three.count(), [claude, codex, newest + 3], "said once");
}

/// What Antigravity does beside Claude is told to every phone, as somebody's each can name.
#[tokio::test(start_paused = true)]
async fn what_it_does_beside_claude_is_told_to_every_phone() {
    use Provider::{Antigravity, Claude};

    let mut three = Three::new().await;
    let both = Account {
        providers: alone(Antigravity).providers,
        ..work()
    };
    three.api.machine.have(vec![both]);
    let mut said = entry(ConversationState::Replying, false);
    said.provider = Antigravity;
    three.api.chats.tell(ChatChange::Listed(Box::new(said)));
    three.passes(20).await;
    let whose = three.told().map(|(_, _, works)| works);
    assert_eq!(whose, [vec![Claude], vec![Antigravity], vec![Antigravity]]);
}
