//! What the plugin's store holds, and the store with its limits.

use std::sync::Arc;
use std::time::Duration;

use cm_plugin_channel::LogLevel;
use wasmtime::component::ResourceTable;
use wasmtime::{Engine, Store, UpdateDeadline};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::busy::Busy;
use crate::channel::Channel;
use crate::limits::Limiter;
use crate::link::LogStream;

pub(crate) struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limiter: Limiter,
}

impl State {
    pub(crate) fn new(channel: &Arc<Channel>, memory: Option<u64>) -> Self {
        let mut wasi = WasiCtx::builder();
        wasi.stdout(LogStream::new(Arc::clone(channel), LogLevel::Info))
            .stderr(LogStream::new(Arc::clone(channel), LogLevel::Warn))
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false);
        Self {
            wasi: wasi.build(),
            table: ResourceTable::new(),
            limiter: Limiter::new(memory),
        }
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// A store whose plugin is interrupted once it runs `busy_limit` without letting go, and yields
/// to the host's other work at every tick before that.
pub(crate) fn store(
    engine: &Engine,
    state: State,
    busy: &Arc<Busy>,
    busy_limit: Duration,
) -> Store<State> {
    let mut store = Store::new(engine, state);
    store.limiter(|state| &mut state.limiter);
    let hooks = Arc::clone(busy);
    store.call_hook(move |_, hook| {
        hooks.hook(hook);
        Ok(())
    });
    let clock = Arc::clone(busy);
    store.set_epoch_deadline(1);
    store.epoch_deadline_callback(move |_| {
        Ok(if clock.spent() > busy_limit {
            UpdateDeadline::Interrupt
        } else {
            UpdateDeadline::Yield(1)
        })
    });
    store
}
