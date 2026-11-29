use super::bundle::Bundle;
use super::devtools_acceptance::{Config, Result};
use super::session;
use crate::browser::devtools::Hub;
use crate::browser::runtime::{Launch, Session};
use cm_platform::code_signature::SigningIdentity;
use std::io;
use std::sync::Arc;

pub(super) struct Fixture {
    session: Box<dyn Session>,
}

impl Fixture {
    pub(super) async fn launch(config: &Config, launch: Launch) -> Result<Self> {
        let launcher = config
            .launcher
            .as_ref()
            .ok_or_else(|| io::Error::other("the signed fixture launcher is required"))?;
        let bundle = Bundle::load(&config.core, launcher, SigningIdentity::current()?, false)?;
        if !bundle.devtools || bundle.diagnostic {
            return Err(io::Error::other("a production private-CDP core is required").into());
        }
        match session::launch_bundle(launch, Arc::new(bundle), Vec::new()).await {
            Ok(session) => Ok(Self { session }),
            Err(mut failure) => {
                if let Some(retained) = failure.retained.as_mut() {
                    let _ = retained.close().await;
                }
                Err(io::Error::other(format!("fresh fixture launch failed: {failure:?}")).into())
            }
        }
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
