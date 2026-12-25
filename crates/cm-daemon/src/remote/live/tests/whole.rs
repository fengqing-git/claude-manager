//! A real crew behind the phones' methods, notifications and Live Activity: `crew::tests`'
//! fixture, whose events are its own.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use cm_proto::{Event, GiveCrewFolder, HostUsage, TeamMemberRef};
use cm_remote::api::CrewChoices;
use serde_json::json;
use tokio::sync::broadcast;

use crate::crew::Crew;
use crate::crew::tests::Fixture;
use crate::events::EventBus;
use crate::remote::crew::{Crews, SharedFolder};

pub(super) struct Whole {
    crew: Arc<Crew>,
    events: EventBus,
    answered: broadcast::Sender<String>,
}

impl Whole {
    pub(super) fn of(fixture: &Fixture) -> Arc<dyn Crews> {
        Arc::new(Self {
            crew: Arc::clone(&fixture.crew),
            events: fixture.events.clone(),
            answered: broadcast::channel(4).0,
        })
    }
}

#[async_trait]
impl Crews for Whole {
    fn crew(&self) -> Result<Arc<Crew>, cm_proto::ApiError> {
        Ok(Arc::clone(&self.crew))
    }

    fn home(&self) -> PathBuf {
        PathBuf::from("/Users/nobody")
    }

    async fn shared_folders(&self) -> Result<Vec<SharedFolder>, cm_proto::ApiError> {
        Ok(Vec::new())
    }

    async fn give_folder(&self, _give: GiveCrewFolder) -> Result<(), cm_proto::ApiError> {
        Ok(())
    }

    async fn host_usage(&self) -> Result<HostUsage, cm_proto::ApiError> {
        Err(cm_proto::ApiError::internal("no computer"))
    }

    async fn choices(&self, _worker: &TeamMemberRef) -> Result<CrewChoices, cm_proto::ApiError> {
        Ok(CrewChoices::default())
    }

    fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    fn answered(&self) -> broadcast::Receiver<String> {
        self.answered.subscribe()
    }
}

/// What a member and 駕駛員 say of a command: none of it leaves the computer.
pub(super) const SAID_OF_IT: [&str; 3] = ["REASON", "SUMMARY", "ADVICE"];

/// `task` asks to run `command`, which 駕駛員 leaves to the person with its advice. The
/// question's id.
pub(super) async fn asks_for(fixture: &Fixture, task: &str, command: &str) -> String {
    let [reason, summary, advice] = SAID_OF_IT;
    let ask = json!({"question": reason, "command": command, "summary": summary});
    let asked = fixture.member(task, "ask", ask).await.unwrap();
    assert_eq!(asked["asked"], true, "{asked}");
    let question = fixture.view(task).await.question.expect("a question").id;
    let advised = json!({"task": task, "question": question, "to_person": true, "approve": true,
        "answer": advice});
    fixture.lead("answer", advised).await.unwrap();
    question
}
