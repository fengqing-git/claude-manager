//! `InstanceRuntime` against a fake hypervisor and an in-process SSH guest
//! (`cm_instance::testing`): the lifecycle, provisioning, sessions, shares and
//! teardown, without a VM.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod boot;
mod builds;
mod claude_version;
mod conversation_view;
mod conversations;
mod desktop_stop;
mod desktop_update;
mod disk_location;
mod export;
mod fixture;
mod guest_browser;
mod lan;
mod late_projects;
mod local_ssh;
mod meters;
mod packages;
mod provisioning;
mod proxy;
mod receiver_plugins;
mod shares;
mod stop;
mod usage;

use cm_instance::{InstanceState, Provisioning};

fn is_done(state: &InstanceState) -> bool {
    *state
        == InstanceState::Ready {
            provisioning: Provisioning::Done,
        }
}
