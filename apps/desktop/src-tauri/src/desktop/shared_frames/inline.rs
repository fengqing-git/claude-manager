//! The slow way to hand over a frame that could not go through shared memory: the bytes ride
//! in the script itself, to the same channel under the same index, so the page's ordering
//! never waits for a message that will not come.
#![cfg_attr(not(windows), allow(dead_code))]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// A script that delivers `bytes` as an `ArrayBuffer` to the page's channel `channel`.
/// `runCallback` is the entry Tauri's own transfer uses for the same message.
pub(super) fn script(channel: u32, index: usize, bytes: &[u8]) -> String {
    let encoded = STANDARD.encode(bytes);
    format!(
        "(()=>{{const s=atob('{encoded}'),a=new Uint8Array(s.length);\
         for(let i=0;i<s.length;i++)a[i]=s.charCodeAt(i);\
         window.__TAURI_INTERNALS__.runCallback({channel},{{message:a.buffer,index:{index}}})}})()"
    )
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn names_the_channel_and_keeps_the_index() {
        let js = script(42, 7, b"abc");
        assert!(js.contains("runCallback(42,{message:a.buffer,index:7})"));
        assert!(js.contains("atob('YWJj')"));
    }

    #[test]
    fn carries_every_byte() {
        let bytes: Vec<u8> = (0..=255).collect();
        let js = script(1, 0, &bytes);
        let start = js.find("atob('").unwrap() + 6;
        let end = js[start..].find('\'').unwrap() + start;
        assert_eq!(STANDARD.decode(&js[start..end]).unwrap(), bytes);
    }
}
