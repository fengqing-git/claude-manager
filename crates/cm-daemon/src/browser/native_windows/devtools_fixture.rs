use super::bundle::Bundle;
use super::devtools_acceptance::{Config, Result};
use super::real_core;
use super::session;
use crate::browser::devtools::Hub;
use crate::browser::runtime::{Launch, Session};
use std::io;
use std::sync::Arc;

pub(super) struct Fixture {
    session: Box<dyn Session>,
}

impl Fixture {
    pub(super) async fn launch(config: &Config, launch: Launch) -> Result<Self> {
        let bundle = Bundle::load(&config.core, Some(&config.core_manifest_sha256))?;
        if !bundle.devtools {
            return Err(io::Error::other("a production private-CDP core is required").into());
        }
        match session::launch_bundle(launch, Arc::new(bundle)).await {
            Ok(session) => Ok(Self { session }),
            Err(mut failure) => {
                if let Some(retained) = failure.retained.as_mut() {
                    let _ = retained.close().await;
                }
                Err(io::Error::other(format!("fresh fixture launch failed: {failure:?}")).into())
            }
        }
    }

    /// Profile conversions in this process use the configured core, not the installed one.
    pub(super) fn convert_with(config: &Config) -> Result<()> {
        real_core::convert_with(Bundle::load(
            &config.core,
            Some(&config.core_manifest_sha256),
        )?);
        Ok(())
    }

    pub(super) fn hub(&self) -> Result<Arc<Hub>> {
        self.session
            .devtools()
            .ok_or_else(|| io::Error::other("no actual private-CDP hub").into())
    }

    pub(super) fn alive(&self) -> bool {
        self.session.alive()
    }

    pub(super) async fn close(&mut self) -> Result<()> {
        self.session.close().await?;
        Ok(())
    }
}
