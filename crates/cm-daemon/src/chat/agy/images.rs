//! The pictures of a message on their way to `agy`, which takes them inside the line itself. They
//! are kept with the conversation as they go: `agy` tells of none of them again.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_chat::agy::{AgyFact, AgyInput};
use cm_proto::chat::ChatImage;
use serde_json::Value;

use super::runner::AgyRunner;

impl AgyRunner {
    /// Gives the program `line`, which may begin a turn, with `images` in it, or, with one of them
    /// gone, nothing at all.
    pub(super) async fn send_with(
        &mut self,
        mut line: Value,
        images: Vec<ChatImage>,
        begins: bool,
    ) {
        let mut found = Vec::with_capacity(images.len());
        for image in images {
            let read = self.images.read(&self.host, &image.id).await;
            let Some((_, bytes)) = read else {
                tracing::warn!(host = %self.host.id, "an image to send was not kept");
                let reason = "gone".to_owned();
                let fact = AgyFact::ImageFailed {
                    image: image.id,
                    reason,
                };
                self.pending.push_back(AgyInput::Fact(fact));
                return;
            };
            found.push((image.id, bytes));
        }
        fill(&mut line, found.iter().map(|(_, bytes)| bytes.as_slice()));
        self.link.give(&line, begins);
        for (image, bytes) in found {
            self.kept.picture(image, bytes).await;
        }
    }
}

/// Puts the pictures into the empty places the message has for them, in their order.
fn fill<'a>(line: &mut Value, images: impl Iterator<Item = &'a [u8]>) {
    let blocks = line.pointer_mut("/params/prompt");
    let blocks = blocks.and_then(Value::as_array_mut).into_iter().flatten();
    let places = blocks.filter(|block| block["type"] == "image");
    for (place, image) in places.zip(images) {
        place["data"] = STANDARD.encode(image).into();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_picture_goes_into_its_own_place() {
        let mut line = json!({ "id": 7, "params": { "prompt": [
            { "type": "text", "text": "Both of these:" },
            { "type": "image", "mimeType": "image/png", "data": "" },
            { "type": "image", "mimeType": "image/jpeg", "data": "" },
        ]}});
        fill(&mut line, [&b"\x01\x02\x03"[..], b"\x04"].into_iter());
        let prompt = &line["params"]["prompt"];
        assert_eq!(
            prompt[0],
            json!({ "type": "text", "text": "Both of these:" })
        );
        assert_eq!(
            (&prompt[1]["data"], &prompt[2]["data"]),
            (&json!("AQID"), &json!("BA=="))
        );
    }
}
