//! The slow way to hand over a frame that could not go through shared memory: a small script
//! makes the page fetch the frame the shell kept (`desktop_frame_fallback`) and give it to the
//! channel under the same index, so the page's ordering never waits for a message that will not
//! come. If the page cannot get it, it tells the shell to leave this window on Tauri's own
//! transfer and loads itself again, which starts every channel afresh.
#![cfg_attr(not(windows), allow(dead_code))]

/// How often the page asks for the frame before it gives up.
const ATTEMPTS: u32 = 3;

/// The script for message `index` of the page's channel `channel`. `invoke` and `runCallback`
/// are the entries Tauri's own transfer uses for the same message.
pub(super) fn script(channel: u32, index: usize) -> String {
    format!(
        "(async()=>{{const t=window.__TAURI_INTERNALS__;\
         for(let n=0;n<{ATTEMPTS};n++){{try{{\
         const b=await t.invoke('desktop_frame_fallback',{{channel:{channel},index:{index}}});\
         t.runCallback({channel},{{message:b,index:{index}}});return}}\
         catch(e){{await new Promise(r=>setTimeout(r,50*(n+1)))}}}}\
         try{{await t.invoke('desktop_frame_fallback',{{channel:{channel},index:{index},giveUp:true}})}}catch(e){{}}\
         location.reload()}})()"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_channel_and_keeps_the_index() {
        let js = script(42, 7);
        assert!(js.contains("{channel:42,index:7}"));
        assert!(js.contains("runCallback(42,{message:b,index:7})"));
        assert!(js.contains("giveUp:true"));
    }

    #[test]
    fn carries_no_frame_bytes() {
        assert!(script(1, 0).len() < 1024);
    }
}
