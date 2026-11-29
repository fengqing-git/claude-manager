use super::*;

impl Owned {
    pub(super) async fn concurrent_source_reuse(
        &mut self,
        report: &mut Value,
        original: &Value,
        before: &Value,
    ) -> Result<()> {
        self.phase(report, "simultaneous_linux")?;
        self.source = Some(Running::spawn(
            self.source_paths.clone(),
            &self.seed.helper.path,
            self.source_keys.clone(),
        )?);
        let source_id = self.account_id(false)?;
        let target_id = self.account_id(true)?;
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| failed("source_missing"))?;
        let target = self
            .target
            .as_ref()
            .ok_or_else(|| failed("target_missing"))?;
        source
            .ready()
            .await?
            .call::<method::InstanceStart>(StartInstance {
                instance: source_id.to_string(),
                wait: true,
            })
            .await
            .map_err(api_code)?;
        let source_project = self.seed.project(false);
        let target_project = self.seed.project(true);
        let (source_network, target_network) = tokio::try_join!(
            linux_identity::probe(
                source,
                source_id,
                &source_project,
                &self.seed.nonce,
                source_id,
            ),
            linux_identity::probe(
                target,
                target_id,
                &target_project,
                &self.seed.nonce,
                source_id,
            )
        )?;
        linux_identity::simultaneous(&source_network, &target_network)?;
        ensure(
            source_network["mac"] == original["network"]["mac"]
                && target_network["mac"] == report["targetBrowser"]["network"]["mac"],
            "copied_nic_changed_across_boots",
        )?;
        report["simultaneousLinux"] = json!({
            "source":source_network,
            "target":target_network,
            "sourceRunning":running(source, source_id).await?,
            "targetRunning":running(target, target_id).await?,
            "sshVerified":true,
            "distinctBootIds":true,
            "sameNicMac":true
        });
        self.phase(report, "source_reuse")?;
        let reusable = self.browse(false, false, "source-reuse").await?;
        ensure(
            reusable["state"]["fingerprint"] == original["state"]["fingerprint"]
                && reusable["network"]["bootId"] == report["simultaneousLinux"]["source"]["bootId"],
            "source_reuse_identity_changed",
        )?;
        report["sourceReuse"] = reusable;
        let target = self
            .target
            .as_ref()
            .ok_or_else(|| failed("target_missing"))?;
        report["simultaneousLinux"]["targetRunningAfterSourceReuse"] =
            running(target, target_id).await?.into();
        let target_network = linux_identity::probe(
            target,
            target_id,
            &self.seed.project(true),
            &self.seed.nonce,
            source_id,
        )
        .await?;
        ensure(
            target_network == report["simultaneousLinux"]["target"],
            "target_restarted_during_source_reuse",
        )?;
        report["simultaneousLinux"]["targetAfterSourceReuse"] = target_network;
        let canary = self.canary(false, false).await?;
        ensure(
            canary == before["canary"],
            "source_browser_overwrote_canary",
        )?;
        report["localStateCanary"]["sourceAfterReuse"] = canary;
        Ok(())
    }
}

async fn running(daemon: &Running, id: InstanceId) -> Result<bool> {
    let current = daemon
        .ready()
        .await?
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .map_err(api_code)?;
    ensure(
        current.instance.id == id && current.status.state == cm_proto::InstanceState::Running,
        "simultaneous_linux_not_running",
    )?;
    Ok(true)
}
