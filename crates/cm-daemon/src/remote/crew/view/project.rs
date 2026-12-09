use cm_proto::TeamRoleAvatar;
use cm_remote::api as phone;

use super::text::Places;
use super::{View, account, name_of, words, worker};

impl View {
    pub(crate) fn project(&self, project: &cm_proto::CrewProject) -> phone::CrewProject {
        let cm_proto::CrewProject {
            id,
            name,
            from_account,
            folders,
            members,
            capacities,
            ask_before_landing,
            created_at,
            updated_at,
            // Settings of this computer's, kept and shown only there.
            hand_in: _,
            keep_merged_worktrees: _,
            spare_worktrees: _,
            member_commands: _,
            member_read_folders: _,
            machine_command: _,
            dashboard_command: _,
            leads_open_goals: _,
            max_open_goals: _,
        } = project;
        let places = self.places();
        phone::CrewProject {
            id: id.clone(),
            name: name.as_deref().map(name_of),
            from_account: from_account.map(account),
            from_account_name: from_account
                .and_then(|id| self.crew.name_of(&cm_proto::TeamMemberRef::Account(id)))
                .map(|name| name_of(&name)),
            folders: folders.iter().map(|path| self.folder(path)).collect(),
            members: members.iter().map(|card| member(card, &places)).collect(),
            capacities: capacities
                .iter()
                .map(|capacity| phone::CrewCapacity {
                    name: name_of(&capacity.name),
                    limit: capacity.limit,
                })
                .collect(),
            ask_before_landing: *ask_before_landing,
            handbook_changed_at: self.handbook_changed_at(id),
            created_at: *created_at,
            updated_at: *updated_at,
        }
    }

    /// When 監工 changed the handbook, unless the person wrote it since.
    fn handbook_changed_at(&self, project: &str) -> Option<jiff::Timestamp> {
        let handbook = self.crew.handbook(project).ok()?;
        handbook
            .updated_at
            .filter(|_| handbook.by == Some(cm_proto::TeamActor::Lead))
    }

    /// The words `said` as they are kept: a phone that sends `kept` back as it read it changes
    /// nothing of it, though places read shorter there.
    pub(crate) fn as_kept(&self, said: String, kept: &str) -> String {
        if self.places().words(kept) == said {
            kept.to_owned()
        } else {
            said
        }
    }

    /// What 監工 and the person wrote; a phone shows it whole.
    pub(crate) fn handbook(&self, handbook: cm_proto::CrewHandbook) -> phone::CrewHandbook {
        let cm_proto::CrewHandbook {
            project,
            text,
            updated_at,
            by,
            before,
        } = handbook;
        let places = self.places();
        phone::CrewHandbook {
            project,
            text: places.words(&text),
            updated_at,
            by: by.map(words::actor),
            before: before.map(|before| places.words(&before)),
        }
    }
}

fn member(member: &cm_proto::CrewMember, places: &Places) -> phone::CrewMember {
    let cm_proto::CrewMember {
        id,
        name,
        avatar: look,
        worker: who,
        worker_name,
        is_lead,
        model,
        effort,
        tier,
        seats,
        note,
        engine,
        is_held,
        spec_template: _,
        handbook_sections: _,
    } = member;
    phone::CrewMember {
        id: id.clone(),
        name: name_of(name),
        avatar: avatar(look),
        worker: worker(who),
        worker_name: name_of(worker_name),
        is_lead: *is_lead,
        model: model.clone(),
        effort: effort.clone(),
        tier: tier.clone(),
        seats: *seats,
        note: note.as_deref().map(|note| places.words(note)),
        engine: engine.map(words::engine),
        is_held: *is_held,
    }
}

pub(super) fn avatar(avatar: &TeamRoleAvatar) -> phone::CrewAvatar {
    match avatar {
        TeamRoleAvatar::Icon { icon, color } => phone::CrewAvatar::Icon {
            icon: words::icon(*icon),
            color: words::color(*color),
        },
        TeamRoleAvatar::Text { text, color } => phone::CrewAvatar::Text {
            text: text.clone(),
            color: words::color(*color),
        },
        TeamRoleAvatar::Image { version } => phone::CrewAvatar::Image {
            version: version.clone(),
        },
    }
}

/// A card as a phone wrote it; `None` where strict reading already refused it.
pub(crate) fn new_member(card: phone::NewCrewMember) -> Option<cm_proto::NewCrewMember> {
    let phone::NewCrewMember {
        name,
        worker: who,
        avatar,
        is_lead,
        model,
        effort,
        tier,
        seats,
        note,
        engine,
    } = card;
    let avatar = match avatar {
        None => None,
        Some(phone::CrewAvatar::Icon { icon, color }) => Some(TeamRoleAvatar::Icon {
            icon: words::icon_from(icon)?,
            color: words::color_from(color)?,
        }),
        Some(phone::CrewAvatar::Text { text, color }) => Some(TeamRoleAvatar::Text {
            text,
            color: words::color_from(color)?,
        }),
        Some(phone::CrewAvatar::Image { version }) => Some(TeamRoleAvatar::Image { version }),
        Some(phone::CrewAvatar::Unknown) => return None,
    };
    let engine = match engine {
        None => None,
        Some(engine) => Some(words::engine_from(engine)?),
    };
    Some(cm_proto::NewCrewMember {
        name,
        worker: super::worker_from(&who)?,
        avatar,
        is_lead,
        model,
        effort,
        tier,
        seats,
        note,
        engine,
        // Absent: the card keeps its own.
        spec_template: None,
        handbook_sections: None,
    })
}

/// A card as a lineup says it.
pub(super) fn draft(card: &cm_proto::NewCrewMember, places: &Places) -> phone::CrewMemberDraft {
    let cm_proto::NewCrewMember {
        name,
        worker: who,
        avatar: look,
        is_lead,
        model,
        effort,
        tier,
        seats,
        note,
        engine,
        spec_template: _,
        handbook_sections: _,
    } = card;
    phone::CrewMemberDraft {
        name: name_of(name),
        worker: worker(who),
        avatar: look.as_ref().map(avatar),
        is_lead: *is_lead,
        model: model.clone(),
        effort: effort.clone(),
        tier: tier.clone(),
        seats: *seats,
        note: note.as_deref().map(|note| places.words(note)),
        engine: engine.map(words::engine),
    }
}
