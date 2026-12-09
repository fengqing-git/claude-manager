//! Free space of the disks the project's work lands on (`docs/crew.md`〈磁碟空間〉): this
//! computer's volumes, and what the status command says of its machines' disks. A nearly full one
//! is marked. The lead of each goal at work hears once of those the work lands on (the volumes of
//! the project's folders, the startup disk, the machines' disks), until it has room again; other
//! volumes are only marked, and leads and members are not told their names. Nothing waits for it.

mod local;
mod low;
mod said;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_proto::{CrewDisk, CrewMachine, CrewMachines, CrewTaskState};
use serde_json::Value;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(super) use self::said::Said;
use super::FRESH;
use crate::crew::Crew;
use crate::crew::news::News;

/// While a goal is at work its project's disks are looked at this often, besides whenever
/// someone asks for the machines.
const EVERY: Duration = Duration::from_secs(5 * 60);
const AFTER_START: Duration = Duration::from_secs(90);
/// Most disks a goal is remembered to have heard of.
const MAX_TOLD: usize = 64;

#[derive(Default)]
pub(super) struct Disks {
    /// By project, this computer's disks as last read.
    read: Mutex<HashMap<String, (Instant, Vec<CrewDisk>)>>,
    pending: local::Pending,
    /// By goal, the disks its lead heard are nearly full, read from the store once; held while
    /// telling, so that no disk is told of twice.
    told: tokio::sync::Mutex<HashMap<String, BTreeSet<String>>>,
}

/// One disk as the machines view shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    /// Which disk: the machine's name (empty for this computer's) and the disk's.
    key: String,
    words: String,
    is_low: bool,
    has_room: bool,
    /// The work lands on it, so the lead hears of it: a volume of the project's folders, the
    /// startup disk, or a disk the status command reports.
    is_for_lead: bool,
}

impl Seen {
    /// Every disk of the view, this computer's first.
    pub(super) fn of(machines: &CrewMachines) -> Vec<Self> {
        let here = machines.disks.iter().map(|disk| Self::one(None, disk));
        let others = machines.machines.iter().flat_map(|machine| {
            let name = machine.name.as_str();
            machine
                .disks
                .iter()
                .map(move |disk| Self::one(Some(name), disk))
        });
        here.chain(others).collect()
    }

    fn one(machine: Option<&str>, disk: &CrewDisk) -> Self {
        let place = disk.path.as_deref().unwrap_or(&disk.name);
        Self {
            key: format!("{}\n{place}", machine.unwrap_or_default()),
            words: format!(
                "On {}, {}",
                machine.unwrap_or("this computer"),
                low::space(disk)
            ),
            is_low: disk.is_low,
            has_room: low::has_room(disk.free_bytes, disk.total_bytes),
            is_for_lead: machine.is_some() || is_where_work_lands(disk),
        }
    }
}

/// One of this computer's disks that the project's work is written to: a volume of its folders,
/// or the startup disk.
fn is_where_work_lands(disk: &CrewDisk) -> bool {
    disk.has_project || disk.path.as_deref().is_some_and(local::is_startup)
}

/// The disks of a machines view in a line each, for the agents' `machines` tool.
pub(super) struct Lines {
    here: Vec<String>,
    machines: Vec<Vec<String>>,
}

impl Lines {
    /// Takes the disks out of the view. Of this computer's, only those the work lands on: the
    /// names of its other volumes (external disks, network shares) are for the person alone.
    pub(super) fn take(machines: &mut CrewMachines) -> Self {
        let lines = |disks: Vec<CrewDisk>| disks.iter().map(low::line).collect();
        let mut here = std::mem::take(&mut machines.disks);
        here.retain(is_where_work_lands);
        Self {
            here: lines(here),
            machines: machines
                .machines
                .iter_mut()
                .map(|machine| lines(std::mem::take(&mut machine.disks)))
                .collect(),
        }
    }

    /// Puts them into the view's answer.
    pub(super) fn put(self, answer: &mut Value) {
        if !self.here.is_empty() {
            answer["disks"] = Value::from(self.here);
        }
        if let Some(listed) = answer.get_mut("machines").and_then(Value::as_array_mut) {
            for (machine, lines) in listed.iter_mut().zip(self.machines) {
                if !lines.is_empty() {
                    machine["disks"] = Value::from(lines);
                }
            }
        }
    }
}

fn told_key(goal: &str) -> String {
    format!("disks:{goal}:")
}

impl Crew {
    /// This computer's disks for the project, read again once the last reading is not fresh.
    pub(super) async fn local_disks(&self, project: &str) -> Vec<CrewDisk> {
        let disks = &self.machines.disks;
        {
            let read = disks.read.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((at, kept)) = read.get(project)
                && at.elapsed() < FRESH
            {
                return kept.clone();
            }
        }
        let folders = self
            .state()
            .project(project)
            .map(|found| found.view.folders.clone())
            .unwrap_or_default();
        let read = local::read(&folders, &disks.pending).await;
        disks
            .read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(project.to_owned(), (Instant::now(), read.clone()));
        read
    }

    /// What a machines view shows of disks, told in the background.
    pub(super) fn heard_disks(&self, machines: &CrewMachines) {
        let seen = Seen::of(machines);
        let Some(crew) = self.arc() else { return };
        if seen.is_empty() {
            return;
        }
        let project = machines.project.clone();
        tokio::spawn(async move { crew.tell_low_disks(&project, &seen).await });
    }

    /// The lead of each of the project's goals at work hears of disks the work lands on that are
    /// newly nearly full; a disk with room again may be told of again. What is not seen now stays
    /// as it was.
    pub(super) async fn tell_low_disks(&self, project: &str, seen: &[Seen]) {
        let goals = self.goals_at_work(project);
        let mut told = self.machines.disks.told.lock().await;
        for goal in goals {
            if !told.contains_key(&goal) {
                let key = told_key(&goal);
                let kept = self.store.call(move |store| store.crew_mark(&key)).await;
                let heard: BTreeSet<String> = kept
                    .ok()
                    .flatten()
                    .and_then(|kept| serde_json::from_str(&kept).ok())
                    .unwrap_or_default();
                told.insert(goal.clone(), heard);
            }
            let Some(heard) = told.get_mut(&goal) else {
                continue;
            };
            let before = heard.clone();
            heard.retain(|key| !seen.iter().any(|one| one.has_room && one.key == *key));
            let new: Vec<&Seen> = seen
                .iter()
                .filter(|one| one.is_low && one.is_for_lead && !heard.contains(&one.key))
                .collect();
            heard.extend(new.iter().map(|one| one.key.clone()));
            while heard.len() > MAX_TOLD {
                heard.pop_first();
            }
            if *heard != before {
                let key = told_key(&goal);
                let value = serde_json::to_string(&*heard).unwrap_or_default();
                let kept = self
                    .store
                    .call(move |store| store.set_crew_mark(&key, &value))
                    .await;
                if let Err(error) = kept {
                    tracing::warn!(goal, code = %error.code, "could not keep which disks were told of");
                }
            }
            if !new.is_empty() {
                let disks = new.iter().map(|one| one.words.clone()).collect();
                self.tell(&goal, News::DisksLow { disks }, false).await;
            }
        }
    }

    /// The goals with tasks that are not closed, each with its project; archived ones left out.
    fn at_work(&self) -> BTreeSet<(String, String)> {
        let state = self.state();
        state
            .tasks
            .values()
            .filter(|task| task.state != CrewTaskState::Closed)
            .filter(|task| {
                state
                    .goals
                    .get(&task.goal)
                    .is_some_and(|goal| !goal.is_archived)
            })
            .map(|task| (task.project.clone(), task.goal.clone()))
            .collect()
    }

    fn goals_at_work(&self, project: &str) -> Vec<String> {
        self.at_work()
            .into_iter()
            .filter(|(of, _)| of == project)
            .map(|(_, goal)| goal)
            .collect()
    }

    /// Looks at the disks every few minutes until the daemon stops.
    pub(in crate::crew) fn start_disk_watch(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            let mut wait = AFTER_START;
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(wait) => {}
                }
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = crew.check_disks() => {}
                }
                wait = EVERY;
            }
        });
    }

    /// One look at the disks of every project with a goal at work, while not all is paused. The
    /// status command is not run for it: of the machines' disks, what it said last is looked at.
    pub(super) async fn check_disks(&self) {
        if self.state().paused.is_some() {
            return;
        }
        let projects: BTreeSet<String> = self
            .at_work()
            .into_iter()
            .map(|(project, _)| project)
            .collect();
        for project in projects {
            if self.is_closing() {
                return;
            }
            let machines = CrewMachines {
                project: project.clone(),
                build_slots: Default::default(),
                machines: self.said_last(&project),
                problem: None,
                checked_at: None,
                has_command: false,
                chats: None,
                disks: self.local_disks(&project).await,
            };
            self.tell_low_disks(&project, &Seen::of(&machines)).await;
        }
    }

    /// The machines the project's status command told of the last time it ran, while it is still
    /// the project's command. None while it runs: that run tells what it sees itself.
    fn said_last(&self, project: &str) -> Vec<CrewMachine> {
        let Some(command) = self
            .state()
            .project(project)
            .and_then(|found| found.view.machine_command.clone())
        else {
            return Vec::new();
        };
        let slot = self
            .machines
            .checked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(project)
            .cloned();
        let Some(slot) = slot else {
            return Vec::new();
        };
        let Ok(checked) = slot.try_lock() else {
            return Vec::new();
        };
        checked
            .as_ref()
            .filter(|checked| checked.command == command)
            .and_then(|checked| checked.said.clone().ok())
            .unwrap_or_default()
    }
}
