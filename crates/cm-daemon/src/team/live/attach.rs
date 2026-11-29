//! How a message with images reaches a helper. Claude Code takes them inside the message
//! (base64 image blocks of stream-json input); other agents, and images too large to travel
//! inline, get files in the task's worktree that the message names. That folder tells git to
//! ignore it and goes when the task is cleaned up. Blocking where it touches files.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::images::{Image, MAX_INLINE_BYTES};

/// In the worktree; ignored by git through its own `.gitignore`.
pub(in crate::team) const FOLDER: &str = ".cm-attachments";

/// One stream-json user message for Claude Code (`--input-format stream-json`), as a line.
pub(in crate::team) fn claude_message(text: &str, inline: &[&Image]) -> String {
    let mut content: Vec<Value> = inline
        .iter()
        .map(|image| {
            json!({"type": "image", "source": {
                "type": "base64",
                "media_type": image.media_type,
                "data": image.base64(),
            }})
        })
        .collect();
    if !text.is_empty() || content.is_empty() {
        content.push(json!({"type": "text", "text": text}));
    }
    let message = json!({"type": "user", "message": {"role": "user", "content": content}});
    format!("{message}\n")
}

/// Whether Claude Code can take the image inside the message.
pub(in crate::team) fn is_inline(image: &Image) -> bool {
    image.bytes.len() <= MAX_INLINE_BYTES
}

/// `text`, naming the image files for a helper that opens them itself.
pub(in crate::team) fn naming_files(text: &str, paths: &[String]) -> String {
    if paths.is_empty() {
        return text.to_owned();
    }
    let list = paths
        .iter()
        .map(|path| format!("- {path}"))
        .collect::<Vec<_>>()
        .join("\n");
    let lead = if text.trim().is_empty() {
        String::new()
    } else {
        format!("{text}\n\n")
    };
    format!("{lead}Images attached to this message (open these files to see them):\n{list}")
}

/// Writes the images into the worktree as `<message>-<n>.<extension>`; their paths on this
/// computer.
pub(in crate::team) fn save(
    worktree: &Path,
    message: &str,
    images: &[&Image],
) -> io::Result<Vec<PathBuf>> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    let folder = worktree.join(FOLDER);
    match fs::symlink_metadata(&folder) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::create_dir(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        },
        Err(error) => return Err(error),
    }
    // Checked after creating it too: something else may have put a link there meanwhile.
    let metadata = fs::symlink_metadata(&folder)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::other(
            "the attachments folder is not a plain folder",
        ));
    }
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(folder.join(".gitignore"))
    {
        Ok(mut ignore) => ignore.write_all(b"*\n")?,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let mut paths = Vec::with_capacity(images.len());
    for (index, image) in images.iter().enumerate() {
        let path = folder.join(format!("{message}-{}.{}", index + 1, image.extension));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(&image.bytes)?;
        file.sync_all()?;
        paths.push(path);
    }
    Ok(paths)
}

/// Removes the attachments folder of a worktree, never following a link.
pub(in crate::team) fn remove(worktree: &Path) {
    let folder = worktree.join(FOLDER);
    match fs::symlink_metadata(&folder) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            if let Err(error) = fs::remove_dir_all(&folder) {
                tracing::warn!(error = %crate::errors::Chain(&error), "could not remove a task's attached images");
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cm_proto::TeamImage;

    use super::*;

    fn image(bytes: usize) -> Image {
        Image {
            media_type: "image/png",
            extension: "png",
            bytes: Arc::new(vec![7; bytes]),
            view: TeamImage {
                media_type: "image/png".into(),
                width: None,
                height: None,
                thumbnail: None,
            },
        }
    }

    #[test]
    fn claude_gets_images_before_the_words() {
        let small = image(3);
        let line = claude_message("Look at this", &[&small]);
        assert!(line.ends_with('\n'));
        let message: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(message["type"], "user");
        let content = &message["message"]["content"];
        assert_eq!(content[0]["source"]["data"], "BwcH");
        assert_eq!(content[0]["source"]["media_type"], "image/png");
        assert_eq!(content[1]["text"], "Look at this");
        assert!(is_inline(&small));
        assert!(!is_inline(&image(MAX_INLINE_BYTES + 1)));
    }

    #[test]
    fn files_are_written_ignored_named_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (image(3), image(4));
        let paths = save(dir.path(), "m1", &[&first, &second]).unwrap();
        assert_eq!(paths.len(), 2);
        assert_eq!(fs::read(&paths[1]).unwrap(), vec![7; 4]);
        assert_eq!(
            fs::read_to_string(dir.path().join(FOLDER).join(".gitignore")).unwrap(),
            "*\n"
        );
        assert!(
            save(dir.path(), "m1", &[&first]).is_err(),
            "never overwritten"
        );
        let shown: Vec<String> = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        let text = naming_files("Fix this", &shown);
        assert!(text.starts_with("Fix this\n\n") && text.contains("m1-2.png"));
        remove(dir.path());
        assert!(!dir.path().join(FOLDER).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join(FOLDER)).unwrap();
        assert!(save(dir.path(), "m1", &[&image(1)]).is_err());
        remove(dir.path());
        assert!(elsewhere.path().exists());
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }
}
