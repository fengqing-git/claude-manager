use std::time::Duration;

use pretty_assertions::assert_eq;

use super::*;
use crate::state;

/// A plugin built against a later version of the plugin API, with two functions this version of
/// the app does not have. `glow` gives 1 for `some`, 0 for `none`; `shine` gives 100 for an
/// error plus the index of its code.
const LATER: &str = r#"(component
  (import "claude-manager:plugin/later@1.9.0" (instance $later
    (type $code' (enum "denied" "not-found" "invalid" "rate-limited" "unavailable" "internal"
      "from-the-future"))
    (export "code" (type $code (eq $code')))
    (export "glow" (func (result (option string))))
    (export "shine" (func (result (result u32 (error $code)))))
  ))
  (core module $libc
    (memory (export "memory") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) i32.const 256))
  (core instance $libc (instantiate $libc))
  (core func $glow (canon lower (func $later "glow") (memory (core memory $libc "memory"))
    (realloc (core func $libc "realloc"))))
  (core func $shine (canon lower (func $later "shine") (memory (core memory $libc "memory"))))
  (core module $plugin
    (import "libc" "memory" (memory 1))
    (import "host" "glow" (func $glow (param i32)))
    (import "host" "shine" (func $shine (param i32)))
    (func (export "glow") (result i32)
      (call $glow (i32.const 16))
      (i32.load8_u (i32.const 16)))
    (func (export "shine") (result i32)
      (call $shine (i32.const 32))
      (i32.add
        (i32.mul (i32.load8_u (i32.const 32)) (i32.const 100))
        (i32.load8_u (i32.const 36)))))
  (core instance $plugin (instantiate $plugin
    (with "libc" (instance $libc))
    (with "host" (instance (export "glow" (func $glow)) (export "shine" (func $shine))))))
  (func (export "glow") (result u32) (canon lift (core func $plugin "glow")))
  (func (export "shine") (result u32) (canon lift (core func $plugin "shine")))
)"#;

#[tokio::test]
async fn functions_this_app_does_not_have_answer_unavailable() {
    let engine = crate::engine::new().unwrap();
    let compiled = engine.precompile_component(LATER.as_bytes()).unwrap();
    let component = crate::code::load(&engine, &compiled).unwrap();
    let (channel, _outgoing) = Channel::new();
    let channel = Arc::new(channel);
    let host = Host {
        channel: Arc::clone(&channel),
        api: Arc::new(Api::embedded().unwrap()),
        busy: Arc::default(),
    };
    let pre = prepare(&engine, &component, &host).unwrap();
    let state = State::new(&channel, None);
    let mut store = state::store(&engine, state, &host.busy, Duration::from_secs(30));
    let instance = pre.instantiate_async(&mut store).await.unwrap();
    let glow = instance
        .get_typed_func::<(), (u32,)>(&mut store, "glow")
        .unwrap();
    assert_eq!(glow.call_async(&mut store, ()).await.unwrap(), (0,));
    let shine = instance
        .get_typed_func::<(), (u32,)>(&mut store, "shine")
        .unwrap();
    assert_eq!(shine.call_async(&mut store, ()).await.unwrap(), (104,));
}
