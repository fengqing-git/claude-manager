use super::*;

impl Owned {
    pub async fn run(&mut self, report: &mut Value) -> Result<()> {
        let seed = self.seed.clone();
        let source_paths = self.source_paths.clone();
        let target_paths = self.target_paths.clone();
        self.phase(report, "base_clones")?;
        tokio::task::spawn_blocking(move || {
            let image = cm_vm::image::ImageCache::new(
                seed.base_components,
                seed.root.join("unused-downloads"),
                cm_vm::image::ImageSource::default(),
            )
            .map_err(|_| failed("base_cache_failed"))?
            .current()
            .map_err(|_| failed("base_image_failed"))?
            .ok_or_else(|| failed("base_image_missing"))?;
            ensure(
                image.version == "20261001-2618" && image.disk_size == 3_221_225_472,
                "base_image_unexpected",
            )?;
            super::super::config::verify_base(&image.disk)?;
            let hash = whole_hash(&image.disk)?;
            crate::clone_image(&source_paths, &image, &hash)?;
            crate::clone_image(&target_paths, &image, &hash)
        })
        .await
        .map_err(|_| failed("base_worker_failed"))??;
        self.proxy = Some(cm_instance::testing::MockSocks::start().await);
        self.site = Some(Site::start(self.seed.nonce.clone()).await?);
        let proxy = self.proxy.as_ref().ok_or_else(|| failed("proxy_missing"))?;
        let instance =
            daemon::prepare_source(&self.seed, &self.source_paths, proxy, &self.source_keys)?;
        self.id = Some(instance.id);
        self.args = vec![self.seed.nonce.clone(), uuid::Uuid::new_v4().to_string()];
        self.bootstrap = Some(crate::fixture_runtime_with_helper(
            &self.source_paths,
            &instance,
            proxy,
            &self.seed.helper.path,
        )?);
        self.phase(report, "source_linux_fixture")?;
        report["sourceLinux"] = crate::create_fixture(
            self.bootstrap
                .as_ref()
                .ok_or_else(|| failed("bootstrap_missing"))?,
            &self.args,
        )
        .await?;
        self.bootstrap = None;
        self.source = Some(Running::spawn(
            self.source_paths.clone(),
            &self.seed.helper.path,
            self.source_keys.clone(),
        )?);
        self.phase(report, "source_browser_populate")?;
        let original = self.browse(false, true, "source").await?;
        self.site
            .as_ref()
            .ok_or_else(|| failed("site_missing"))?
            .seal_setup();
        report["sourceBrowser"] = original.clone();
        self.phase(report, "source_local_state_canary")?;
        report["localStateCanary"] = json!({"enabled":self.seed.source_encryption_version==1,"injected":self.canary(false,true).await?});
        let before = self.source_snapshot().await?;
        report["sourceBeforeExport"] = before.clone();
        self.phase(report, "archive_create")?;
        let client = self
            .source
            .as_ref()
            .ok_or_else(|| failed("source_missing"))?
            .ready()
            .await?;
        let archive = self.seed.root.join("copy.cmaccount");
        let created = client
            .call::<method::AccountArchiveCreate>(CreateAccountArchive {
                instance_id: instance.id,
                path: archive.to_string_lossy().into_owned(),
                password: cm_model::BackupPassword::from(PASSWORD.to_owned()),
                overwrite: false,
                without_browser: false,
                operation: None,
            })
            .await
            .map_err(api_code)?;
        ensure(
            created.summary.schema == 3
                && created.summary.includes_linux
                && created.summary.conversation_scope == "excluded",
            "archive_scope_mismatch",
        )?;
        report["archiveSummary"] =
            serde_json::to_value(&created.summary).map_err(|_| failed("archive_summary_json"))?;
        let after = self.source_snapshot().await?;
        ensure(after == before, "source_changed_during_export")?;
        report["sourceAfterExport"] = after;
        report["sourceUnchangedByExport"] = true.into();
        self.phase(report, "archive_session_commands")?;
        let path = archive.clone();
        let id = instance.id;
        let url = self
            .site
            .as_ref()
            .ok_or_else(|| failed("site_missing"))?
            .url("app");
        let nonce = self.seed.nonce.clone();
        let canary_required = self.seed.source_encryption_version == 1;
        let archived_sessions = tokio::task::spawn_blocking(move || {
            session_archive::inspect(&path, id, &url, &nonce, canary_required)
        })
        .await
        .map_err(|_| failed("archive_session_worker_failed"))??;
        let source_sessions: sessions::Snapshot =
            serde_json::from_value(before["sessions"].clone())
                .map_err(|_| failed("source_session_evidence_invalid"))?;
        sessions::verify_export(&source_sessions, &archived_sessions)?;
        ensure(
            serde_json::to_value(&archived_sessions.canary)
                .map_err(|_| failed("archive_canary_json"))?
                == before["canary"],
            "archive_canary_changed",
        )?;
        report["archiveSessions"] = serde_json::to_value(&archived_sessions)
            .map_err(|_| failed("archive_session_evidence_json"))?;
        self.source
            .as_mut()
            .ok_or_else(|| failed("source_missing"))?
            .close()
            .await?;
        self.source = None;
        report["sourceDaemonStoppedAfterExport"] = true.into();
        self.target = Some(Running::spawn(
            self.target_paths.clone(),
            &self.seed.helper.path,
            self.target_keys.clone(),
        )?);
        self.phase(report, "archive_import")?;
        let client = self
            .target
            .as_ref()
            .ok_or_else(|| failed("target_missing"))?
            .ready()
            .await?;
        let imported = client
            .call::<method::AccountArchiveImport>(OpenAccountArchive {
                path: archive.to_string_lossy().into_owned(),
                password: cm_model::BackupPassword::from(PASSWORD.to_owned()),
                operation: None,
            })
            .await
            .map_err(api_code)?;
        let target_id = imported.id;
        self.target_id = Some(target_id);
        ensure(target_id != instance.id, "imported_uuid_was_reused")?;
        report["accountIdentity"] =
            json!({"source":instance.id,"target":target_id,"independent":true});
        let directory = self.target_paths.instance_dir(target_id);
        let target_machine =
            tokio::task::spawn_blocking(move || linux_identity::machine_state(&directory))
                .await
                .map_err(|_| failed("target_machine_worker_failed"))??;
        ensure(
            target_machine == before["virtualMachine"],
            "imported_machine_identity_changed",
        )?;
        report["virtualMachineCopy"] = json!({
            "source":before["virtualMachine"],
            "target":target_machine,
            "identical":true
        });
        let local = client
            .call::<method::BrowserLocalServicesList>(BrowserLocalServicesQuery {
                instance: target_id.to_string(),
            })
            .await
            .map_err(api_code)?;
        ensure(local.is_empty(), "host_permissions_were_imported")?;
        let mcp = client.call::<method::McpList>(()).await.map_err(api_code)?;
        ensure(
            mcp.servers
                .iter()
                .find(|server| server.id == "builtin:chrome-devtools")
                .is_some_and(|server| server.disabled_for.contains(&target_id)),
            "mcp_permission_was_imported",
        )?;
        let target_identity = daemon::identity(&self.target_paths, &self.target_keys, target_id)?;
        ensure(
            target_identity["seedSha256"] == before["identity"]["seedSha256"]
                && target_identity["encryptionVersion"] == 1
                && target_identity["keyPresent"] == true
                && target_identity["keyReference"] != before["identity"]["keyReference"],
            "imported_browser_identity_mismatch",
        )?;
        if self.seed.source_encryption_version == 1 {
            ensure(
                target_identity["keySha256"] != before["identity"]["keySha256"],
                "imported_browser_key_was_reused",
            )?;
        }
        report["targetIdentity"] = target_identity;
        let paths = self.target_paths.clone();
        let keys = self.target_keys.clone();
        let id = target_id;
        let url = self
            .site
            .as_ref()
            .ok_or_else(|| failed("site_missing"))?
            .url("app");
        let nonce = self.seed.nonce.clone();
        let target_sessions = tokio::task::spawn_blocking(move || {
            let key = daemon::browser_key(&paths, &keys, id)?;
            sessions::snapshot(
                &paths.instance_dir(id).join("browser"),
                key.as_ref(),
                &url,
                &nonce,
            )
        })
        .await
        .map_err(|_| failed("target_session_worker_failed"))??;
        report["sessionTransfer"] =
            sessions::verify_import(&source_sessions, &archived_sessions, &target_sessions)?;
        self.phase(report, "target_browser_verify")?;
        let restored = self.browse(true, false, "target").await?;
        ensure(
            restored["state"]["fingerprint"] == original["state"]["fingerprint"],
            "imported_browser_fingerprint_changed",
        )?;
        report["targetBrowser"] = restored;
        let canary = self.canary(true, false).await?;
        ensure(
            canary == before["canary"],
            "target_browser_overwrote_canary",
        )?;
        report["localStateCanary"]["targetAfterBrowserClose"] = canary;
        self.phase(report, "target_linux_verify")?;
        self.target
            .as_ref()
            .ok_or_else(|| failed("target_missing"))?
            .ready()
            .await?
            .call::<method::InstanceStart>(StartInstance {
                instance: target_id.to_string(),
                wait: true,
            })
            .await
            .map_err(api_code)?;
        report["targetLinux"] = super::super::checks::linux(
            self.target
                .as_ref()
                .ok_or_else(|| failed("target_missing"))?,
            target_id,
            &self.seed.project(true),
            &self.args,
        )
        .await?;
        ensure(
            report["targetLinux"]["complete"] == true
                && report["targetLinux"]["uid"] == report["sourceLinux"]["uid"]
                && report["targetLinux"]["gid"] == report["sourceLinux"]["gid"],
            "linux_copy_mismatch",
        )?;
        self.concurrent_source_reuse(report, &original, &before)
            .await?;
        Self::stop_runtime(
            self.target
                .as_ref()
                .ok_or_else(|| failed("target_missing"))?,
            target_id,
        )
        .await?;
        self.target
            .as_mut()
            .ok_or_else(|| failed("target_missing"))?
            .close()
            .await?;
        self.target = None;
        report["targetDaemonStopped"] = true.into();
        report["site"] = self
            .site
            .as_ref()
            .ok_or_else(|| failed("site_missing"))?
            .report();
        ensure(
            report["site"]["seedResponses"] == 1,
            "cookie_state_was_recreated",
        )?;
        self.phase(report, "verified")
    }
}
