//! The plugin's memory limit and the clock that interrupts it.

use std::time::Duration;

use wasmtime::{Engine, ResourceLimiter};

/// How often Wasmtime looks at the time the plugin has run.
pub(crate) const TICK: Duration = Duration::from_millis(10);

const MAX_INSTANCES: usize = 64;
const MAX_TABLES: usize = 64;
const MAX_MEMORIES: usize = 16;
const MAX_TABLE_ELEMENTS: usize = 1 << 20;

/// The plugin's memories together may hold at most `memory` bytes.
#[derive(Debug)]
pub(crate) struct Limiter {
    memory: Option<usize>,
    used: usize,
}

impl Limiter {
    pub(crate) fn new(memory: Option<u64>) -> Self {
        Self {
            memory: memory.map(|bytes| usize::try_from(bytes).unwrap_or(usize::MAX)),
            used: 0,
        }
    }
}

impl ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let growth = desired.saturating_sub(current);
        let after = self.used.saturating_add(growth);
        if self.memory.is_some_and(|limit| after > limit) {
            // `memory.grow` fails, as when a computer runs out; the plugin may cope.
            return Ok(false);
        }
        self.used = after;
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= MAX_TABLE_ELEMENTS)
    }

    fn instances(&self) -> usize {
        MAX_INSTANCES
    }

    fn tables(&self) -> usize {
        MAX_TABLES
    }

    fn memories(&self) -> usize {
        MAX_MEMORIES
    }
}

/// Advances `engine`'s epoch every [`TICK`] for the rest of the process.
pub(crate) fn tick(engine: Engine) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("epoch".into())
        .spawn(move || {
            loop {
                std::thread::sleep(TICK);
                engine.increment_epoch();
            }
        })
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memories_share_one_limit() {
        let mut limiter = Limiter::new(Some(100));
        assert!(limiter.memory_growing(0, 60, None).unwrap());
        assert!(!limiter.memory_growing(0, 60, None).unwrap());
        assert!(limiter.memory_growing(60, 100, None).unwrap());
        assert!(!limiter.memory_growing(100, 101, None).unwrap());
        let mut official = Limiter::new(None);
        assert!(official.memory_growing(0, usize::MAX / 2, None).unwrap());
    }
}
