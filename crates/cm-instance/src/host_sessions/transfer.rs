use super::{
    Cached, Directory, HostSessionSync, HostSessionSyncReport, conflicts, files, interrupted,
    paths, records, session_id, stamp_file, stamp_path,
};
use crate::spec::Project;
use std::fs::FileTimes;
use std::io;
use std::sync::atomic::AtomicBool;

impl HostSessionSync {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn transfer(
        &mut self,
        source: &Directory,
        target: &Directory,
        archive: &Directory,
        projects: &[Project],
        guest: bool,
        stop: &AtomicBool,
        report: &mut HostSessionSyncReport,
    ) -> io::Result<()> {
        for name in source.entries()? {
            if !guest
                && !projects.iter().any(|project| {
                    paths::project_prefixes(&project.path)
                        .iter()
                        .any(|prefix| name.starts_with(&prefix[..prefix.len().min(200)]))
                })
            {
                continue;
            }
            let folder = match source.child(&name, false) {
                Ok(folder) => folder,
                Err(error) => {
                    report.reject(&error);
                    continue;
                }
            };
            let entries = match folder.entries() {
                Ok(entries) => entries,
                Err(error) => {
                    report.reject(&error);
                    continue;
                }
            };
            for file_name in entries {
                if session_id(&file_name).is_none() {
                    continue;
                }
                interrupted(stop)?;
                if let Err(error) = self.transfer_one(
                    &folder, &name, &file_name, target, archive, projects, guest, report,
                ) {
                    report.reject(&error);
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn transfer_one(
        &mut self,
        folder: &Directory,
        project_name: &str,
        file_name: &str,
        target: &Directory,
        archive: &Directory,
        projects: &[Project],
        guest: bool,
        report: &mut HostSessionSyncReport,
    ) -> io::Result<()> {
        let id = session_id(file_name).expect("validated session name");
        let file = folder.open_file(file_name, false)?;
        let stamp = stamp_file(&file)?;
        let key = folder.path.join(file_name);
        if let Some(cached) = self.stamps.get(&key)
            && cached.source == stamp
            && cached.scope == projects
            && stamp_path(&cached.target).is_ok_and(|found| found == cached.target_stamp)
        {
            let target_name = cached
                .target
                .parent()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .ok_or(io::ErrorKind::InvalidData)?;
            let target_folder = target.child(target_name, false)?;
            if cached.unpreserved {
                let settled =
                    self.preserve_conflict(&file, &stamp, archive, file_name, guest, report)?;
                if let Some(cached) = self.stamps.get_mut(&key) {
                    cached.unpreserved = !settled;
                }
            }
            return self.sync_titles(folder, &target_folder, id, archive, guest, report);
        }
        let Some(session) = records::scan(&file, id, projects, guest, false, false)? else {
            return Ok(());
        };
        if stamp_file(&file)? != stamp {
            return Err(records::rejected(records::Rejection::Changed));
        }
        let host_cwd = session.cwd.to_str().ok_or(io::ErrorKind::InvalidData)?;
        let guest_cwd =
            crate::guest_path::guest_path(&session.cwd).ok_or(io::ErrorKind::InvalidData)?;
        if records::project_key(if guest { &guest_cwd } else { host_cwd }) != project_name {
            return Err(records::rejected(records::Rejection::Scope));
        }
        let target_name = records::project_key(if guest { host_cwd } else { &guest_cwd });
        let target_folder = target.child(&target_name, true)?;
        let (target_file, created) = target_folder.append_file(file_name)?;
        let target_stamp = stamp_file(&target_file)?;
        let existing = match records::scan(&target_file, id, projects, !guest, true, false)? {
            Some(session) => session.index,
            None if target_stamp.len == 0 => records::Index::default(),
            None => return Err(records::rejected(records::Rejection::Invalid)),
        };
        let spool_name = format!("{}{}", conflicts::SPOOL, uuid::Uuid::new_v4());
        let spool = archive.create_file(&spool_name)?;
        let result = (|| {
            let merged = records::merge(&file, &session.index, &spool, existing, !guest)?;
            if stamp_file(&file)? != stamp || stamp_file(&target_file)? != target_stamp {
                return Err(records::rejected(records::Rejection::Changed));
            }
            let unpreserved = merged.conflicts
                && !self.preserve_conflict(&file, &stamp, archive, file_name, guest, report)?;
            if merged.bytes > 0 {
                files::copy_append(&spool, &target_file)?;
                if created
                    && target_stamp.len == 0
                    && target_file.metadata()?.len() == merged.bytes
                    && let Some(modified) = stamp.modified
                {
                    target_file.set_times(FileTimes::new().set_modified(modified))?;
                }
                if guest {
                    report.exported += 1;
                } else {
                    report.imported += 1;
                }
            }
            let target_stamp = stamp_file(&target_file)?;
            self.stamps.insert(
                key,
                Cached {
                    source: stamp,
                    scope: projects.to_vec(),
                    target: target_folder.path.join(file_name),
                    target_stamp,
                    cwd: session.cwd.clone(),
                    unpreserved,
                },
            );
            Ok(())
        })();
        let cleanup = archive.remove_owned(&spool_name, &spool);
        result?;
        cleanup?;
        self.sync_titles(folder, &target_folder, id, archive, guest, report)
    }
}
