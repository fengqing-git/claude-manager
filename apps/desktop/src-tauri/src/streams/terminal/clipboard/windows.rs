use bytes::Bytes;
use cm_proto::ApiError;

pub(super) fn read() -> Result<Option<Bytes>, ApiError> {
    cm_platform::clipboard_image::read_png()
        .map(|image| image.map(|image| Bytes::from(image.into_png())))
        .map_err(|error| ApiError::invalid_request(error.to_string()))
}
