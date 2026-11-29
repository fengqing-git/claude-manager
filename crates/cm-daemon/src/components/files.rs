//! The files behind the Linux base image: finished downloads and removal.

use std::path::Path;

/// Moves `linux` aside into the trash and erases it there, and drops partial downloads.
/// Blocking.
pub(super) fn discard(linux: &Path, downloads: &Path, trashed: &Path) -> std::io::Result<()> {
    match std::fs::rename(linux, trashed) {
        Ok(()) => {
            let trashed = trashed.to_owned();
            std::thread::spawn(move || crate::handlers::instances::erase(&trashed));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::fs::create_dir_all(linux)?;
    if let Ok(entries) = std::fs::read_dir(downloads) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let name = entry.file_name();
            let is_image_download = name.to_str().is_some_and(|name| name.contains(".tar.xz"));
            if is_image_download && path.is_file() {
                std::fs::remove_file(&path)?;
            }
        }
    }
    Ok(())
}

/// Whether `downloads` holds a finished image archive. Unsure counts as yes.
pub(super) async fn has_complete_download(downloads: &Path) -> bool {
    let mut entries = match tokio::fs::read_dir(downloads).await {
        Ok(entries) => entries,
        Err(error) => return error.kind() != std::io::ErrorKind::NotFound,
    };
    loop {
        match entries.next_entry().await {
            Ok(Some(entry)) => {
                if entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.ends_with(".tar.xz"))
                {
                    return true;
                }
            }
            Ok(None) => return false,
            Err(_) => return true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_finished_archive_counts_as_unpacking() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("downloads");
        assert!(!has_complete_download(&downloads).await);
        std::fs::create_dir(&downloads).unwrap();
        std::fs::write(downloads.join("20261001-2618.tar.xz.part"), b"partial").unwrap();
        assert!(!has_complete_download(&downloads).await);
        std::fs::write(downloads.join("20261001-2618.tar.xz"), b"whole").unwrap();
        assert!(has_complete_download(&downloads).await);
    }
}
