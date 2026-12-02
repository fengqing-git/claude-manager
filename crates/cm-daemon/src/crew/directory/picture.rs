//! Pictures on member cards, beside the old teams' (`teams::picture`).

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{
    ApiError, CrewMemberTarget, CrewProject, MAX_AVATAR_INPUT_BYTES, SetCrewMemberImage,
    TeamRoleAvatar, TeamRoleImage,
};

use super::member_not_found;
use super::validate::fitting_avatar;
use crate::avatar::picture as pictures;
use crate::crew::Crew;
use crate::errors::{Chain, api};
use crate::teams::picture;

impl Crew {
    pub(crate) async fn set_member_image(
        self: &Arc<Self>,
        params: SetCrewMemberImage,
    ) -> Result<CrewProject, ApiError> {
        let project = self.project(&params.project)?;
        project
            .member(&params.member)
            .ok_or_else(|| member_not_found(&params.member))?;
        let Some(data) = params.data else {
            return self
                .clear_member_image(&params.project, &params.member)
                .await;
        };
        if data.len() as u64 > MAX_AVATAR_INPUT_BYTES.div_ceil(3) * 4 + 4 {
            return Err(pictures::invalid("the picture is larger than 10 MB"));
        }
        let bytes = STANDARD
            .decode(data.trim())
            .map_err(|_| pictures::invalid("the picture is not base64"))?;
        drop(data);
        let prepared = pictures::prepare(bytes, params.crop).await?;
        let (root, team, member) = (
            self.pictures.clone(),
            params.project.clone(),
            params.member.clone(),
        );
        let png = prepared.png;
        tokio::task::spawn_blocking(move || {
            let staged = picture::stage(&root, &team, &png)?;
            picture::publish(staged, &root, &team, &member)
        })
        .await
        .map_err(api)?
        .map_err(|error| {
            tracing::warn!(error = %Chain(&error), "could not save a member's picture");
            ApiError::internal("could not save the member's picture")
        })?;
        let version = prepared.version;
        self.change_project(&params.project, |project| {
            let member = project
                .view
                .members
                .iter_mut()
                .find(|member| member.id == params.member)
                .ok_or_else(|| member_not_found(&params.member))?;
            member.avatar = TeamRoleAvatar::Image { version };
            Ok(())
        })
        .await
    }

    async fn clear_member_image(
        self: &Arc<Self>,
        project: &str,
        member: &str,
    ) -> Result<CrewProject, ApiError> {
        let changed = self
            .change_project(project, |found| {
                let card = found
                    .view
                    .members
                    .iter_mut()
                    .find(|card| card.id == member)
                    .ok_or_else(|| member_not_found(member))?;
                if matches!(card.avatar, TeamRoleAvatar::Image { .. }) {
                    card.avatar = fitting_avatar(&card.name, card.is_lead);
                }
                Ok(())
            })
            .await?;
        self.remove_picture(project, member).await;
        Ok(changed)
    }

    pub(crate) async fn member_image(
        &self,
        params: CrewMemberTarget,
    ) -> Result<Option<TeamRoleImage>, ApiError> {
        let project = self.project(&params.project)?;
        let member = project
            .member(&params.member)
            .ok_or_else(|| member_not_found(&params.member))?;
        if !matches!(member.avatar, TeamRoleAvatar::Image { .. }) {
            return Ok(None);
        }
        let root = self.pictures.clone();
        let read = tokio::task::spawn_blocking(move || {
            picture::read(&root, &params.project, &params.member)
        })
        .await
        .map_err(api)?;
        let png = read.unwrap_or_else(|error| {
            tracing::warn!(error = %Chain(&error), "could not read a member's picture");
            None
        });
        Ok(png.map(|png| TeamRoleImage {
            version: pictures::version_of(&png),
            data_url: format!("data:image/png;base64,{}", STANDARD.encode(&png)),
        }))
    }

    pub(in crate::crew) async fn remove_picture(&self, project: &str, member: &str) {
        let (root, project, member) =
            (self.pictures.clone(), project.to_owned(), member.to_owned());
        let removed =
            tokio::task::spawn_blocking(move || picture::remove_role(&root, &project, &member))
                .await;
        if let Ok(Err(error)) = removed {
            tracing::warn!(error = %Chain(&error), "could not remove a member's picture");
        }
    }

    /// Takes a deleted project's pictures (and only those: its old tasks' files stay).
    pub(in crate::crew) async fn remove_pictures(&self, project: &str) {
        let members: Vec<String> = match self.project(project) {
            Ok(project) => project
                .view
                .members
                .into_iter()
                .map(|member| member.id)
                .collect(),
            Err(_) => return,
        };
        for member in members {
            self.remove_picture(project, &member).await;
        }
    }
}
