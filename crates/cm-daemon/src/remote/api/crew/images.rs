//! Pictures a phone sends for 協作.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_proto as local;
use cm_remote::api::{
    ApiError, CrewImageAdded, CrewImageFor, CrewProject, SetCrewMemberImage, UploadedCrewImage,
};

use super::errors::to_phone;
use crate::remote::crew::Crews;
use crate::remote::crew::view::Sight;

/// Keeps an uploaded picture for a message to its owner.
pub(super) async fn add(
    crews: &Arc<dyn Crews>,
    image: UploadedCrewImage,
) -> Result<CrewImageAdded, ApiError> {
    let crew = crews.crew().map_err(|error| to_phone(&error))?;
    let owner = match image.owner {
        CrewImageFor::Project { project } => project,
        CrewImageFor::Goal { goal } => goal,
        CrewImageFor::Task { task } => task,
        CrewImageFor::Member { .. } => return Err(ApiError::Internal),
    };
    let added = crew
        .add_image(local::AddTeamImage {
            job: owner,
            data: STANDARD.encode(&image.bytes),
        })
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(CrewImageAdded { id: added.id })
}

pub(super) async fn set_member(
    crews: &Arc<dyn Crews>,
    request: SetCrewMemberImage,
    picture: Option<UploadedCrewImage>,
    sight: Sight,
) -> Result<CrewProject, ApiError> {
    let view = crews
        .view()
        .map_err(|error| to_phone(&error))?
        .for_phone(sight);
    let project = view
        .crew
        .set_member_image(local::SetCrewMemberImage {
            project: request.project,
            member: request.member,
            data: picture.map(|picture| STANDARD.encode(&picture.bytes)),
            crop: request.crop.map(|crop| local::AvatarCrop {
                x: f64::from(crop.x),
                y: f64::from(crop.y),
                size: f64::from(crop.size),
            }),
        })
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(view.project(&project))
}
