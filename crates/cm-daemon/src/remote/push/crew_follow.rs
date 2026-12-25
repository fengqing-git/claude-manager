//! The crew's news out of the daemon's events for [`super::crew`], and keeping what phones were
//! told of it.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::Event;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::crew::{News, Told};
use super::crew_alerts::Alert;
use crate::crew::Crew;
use crate::remote::crew::Crews;

/// How often a crew that cannot be read yet is looked at again.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// The crew's news, out of all the daemon's events, until it stops.
pub(crate) fn follow(
    crews: &Arc<dyn Crews>,
    shutdown: CancellationToken,
) -> mpsc::UnboundedReceiver<News> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let (mut events, mut answered) = (crews.events(), crews.answered());
    let crews = Arc::clone(crews);
    tokio::spawn(async move {
        let beginning = async {
            let crew = taken_up(&crews).await;
            let _ = sender.send(News::Told(told_before(&crew).await));
            for news in waiting(&crew).await {
                let _ = sender.send(news);
            }
        };
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = beginning => {}
        }
        if crews.recovered_from_crash() && sender.send(News::Alert(Alert::Crashed)).is_err() {
            return;
        }
        loop {
            let news = tokio::select! {
                () = shutdown.cancelled() => return,
                goal = answered.recv() => match goal {
                    Ok(goal) => News::Answered(goal),
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                },
                event = events.recv() => match event {
                    Ok(Event::CrewTask(task)) => News::Task(task),
                    Ok(Event::CrewGoal(goal)) => News::Goal(goal),
                    Ok(Event::CrewLineup(lineup)) => News::Lineup(lineup),
                    Ok(Event::CrewInbox(inbox)) => News::Inbox(inbox),
                    Ok(Event::CrewWorkers(workers)) => News::Workers(workers),
                    Ok(Event::CrewProjectRemoved(removed)) => News::ProjectRemoved(removed.id),
                    Ok(other) => match Alert::of(&other) {
                        Some(alert) => News::Alert(alert),
                        None => continue,
                    },
                    Err(RecvError::Lagged(_)) => News::Lagged,
                    Err(RecvError::Closed) => return,
                },
            };
            if sender.send(news).is_err() {
                return;
            }
        }
    });
    receiver
}

/// The crew, once it holds all that an earlier daemon left.
async fn taken_up(crews: &Arc<dyn Crews>) -> Arc<Crew> {
    loop {
        match crews.crew() {
            Ok(crew) if crew.was_taken_up() => return crew,
            _ => tokio::time::sleep(LOOK_AGAIN).await,
        }
    }
}

/// What earlier daemons told.
async fn told_before(crew: &Crew) -> Told {
    match crew.phones_told().await {
        Ok(told) => told
            .and_then(|told| serde_json::from_str(&told).ok())
            .unwrap_or_default(),
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read what phones were told of the crew");
            Told::default()
        }
    }
}

/// What waits for the person as the daemon starts that no task and no goal says: it may have come
/// as the last one ended.
async fn waiting(crew: &Crew) -> Vec<News> {
    let mut news = Vec::new();
    match crew.pending_lineups().await {
        Ok(lineups) => {
            let lineups = lineups.into_iter().map(Box::new);
            news.extend(lineups.map(News::Lineup));
        }
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read which lineups wait for the person");
        }
    }
    for project in crew.projects() {
        // One that just went has none.
        if let Ok(inbox) = crew.inbox(&project.id).await {
            news.push(News::Inbox(Box::new(inbox)));
        }
    }
    news
}

/// Keeps what was told, the latest, in a task of its own.
pub(crate) struct Keeper {
    told: mpsc::UnboundedSender<Told>,
    task: JoinHandle<()>,
}

impl Keeper {
    pub(crate) fn new(crews: &Arc<dyn Crews>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded_channel::<Told>();
        let crews = Arc::clone(crews);
        let task = tokio::spawn(async move {
            while let Some(mut told) = receiver.recv().await {
                while let Ok(later) = receiver.try_recv() {
                    told = later;
                }
                let (Ok(crew), Ok(told)) = (crews.crew(), serde_json::to_string(&told)) else {
                    continue;
                };
                if let Err(error) = crew.keep_phones_told(told).await {
                    tracing::warn!(code = %error.code, "could not keep what phones were told of the crew");
                }
            }
        });
        Self { told: sender, task }
    }

    pub(crate) fn keep(&self, told: Told) {
        let _ = self.told.send(told);
    }

    /// Waits until all of it is kept; nothing is after that.
    pub(crate) async fn finish(&mut self) {
        self.told = mpsc::unbounded_channel().0;
        let _ = (&mut self.task).await;
    }
}
