//! The owned documents and realm scripts. Every document lays out text as soon as it is
//! parsed, then samples the account-derived values in each realm it starts.

use serde_json::json;

/// Font families the fixture serves as web fonts, in order.
pub(super) const WEB_FONTS: [&str; 2] = ["CmStressWeb0", "CmStressWeb1"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Top,
    Popup,
    Frame,
    Secure,
}

impl Role {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "top" => Self::Top,
            "popup" => Self::Popup,
            "frame" => Self::Frame,
            "secure" => Self::Secure,
            _ => return None,
        })
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Popup => "popup",
            Self::Frame => "frame",
            Self::Secure => "secure",
        }
    }

    /// The realms a document of this role must report.
    pub(super) fn realms(self) -> &'static [&'static str] {
        match self {
            Self::Top | Self::Popup => &["window", "dedicated", "shared"],
            Self::Frame => &["window", "dedicated"],
            Self::Secure => &[
                "window",
                "dedicated",
                "shared",
                "audio_worklet",
                "paint_worklet",
                "service",
            ],
        }
    }
}

pub(super) fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 48
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".-".contains(&byte))
}

/// The `cmStressResult` string a document published, read from an `evaluate_script` reply.
/// The official server returns the value JSON-encoded, so the string arrives quoted and
/// escaped; an unquoted reply is returned as it is.
pub(super) fn published_result(reply: &str) -> String {
    ["\"CMOK:", "\"CMERR:"]
        .iter()
        .filter_map(|marker| reply.find(marker))
        .min()
        .and_then(|at| {
            serde_json::Deserializer::from_str(&reply[at..])
                .into_iter::<String>()
                .next()?
                .ok()
        })
        .unwrap_or_else(|| reply.to_owned())
}

const SIGNATURE: &str = r#"
const cmFontNames=['Arial','Helvetica','Helvetica Neue','Times New Roman','Times','Courier New','Courier','Georgia','Verdana','Tahoma','Trebuchet MS','Impact','Comic Sans MS','Palatino','Menlo','Monaco','Consolas','Segoe UI','Calibri','Cambria','Gill Sans','Futura','Optima','Avenir','Lucida Grande','Microsoft YaHei','Microsoft JhengHei','PingFang TC','Hiragino Sans','Yu Gothic','Malgun Gothic','Noto Sans'];
function cmHash(bytes){let a=0x811c9dc5,b=0x9e3779b9;for(let i=0;i<bytes.length;i++){a=Math.imul(a^bytes[i],0x01000193);b=Math.imul(b^bytes[i],0x5bd1e995);b^=b>>>15;}return (a>>>0).toString(16).padStart(8,'0')+(b>>>0).toString(16).padStart(8,'0');}
function cmSig(){
  const nav=self.navigator,s={hc:nav.hardwareConcurrency,dm:('deviceMemory' in nav)?nav.deviceMemory:null};
  const c=typeof OffscreenCanvas==='function'?new OffscreenCanvas(64,24):null,x=c&&c.getContext('2d',{willReadFrequently:true});
  if(!x){s.canvas='unavailable';return s;}
  x.fillStyle='rgb(120,134,200)';x.fillRect(0,0,64,24);
  const d=x.getImageData(0,0,16,8).data;let exact=true;
  for(let i=0;i<d.length;i+=4)if(d[i]!==120||d[i+1]!==134||d[i+2]!==200||d[i+3]!==255){exact=false;break;}
  s.canvasExact=exact;
  x.fillStyle='rgb(10,20,30)';x.font='15px serif';x.fillText('Cm Ωé 漢 fp',2,17);
  s.canvasText=cmHash(x.getImageData(0,0,64,24).data);
  const w=[],t='mmmmmmmmlli10OQ@';
  for(const f of cmFontNames){x.font='32px "'+f+'",monospace';w.push(Math.round(x.measureText(t).width*64));}
  x.font='32px monospace';w.push(Math.round(x.measureText(t).width*64));
  s.fonts=cmHash(new TextEncoder().encode(w.join(',')));
  return s;
}
const cmFailure=e=>String((e&&e.message)||e).slice(0,160);
"#;

const EARLY: &str = r#"
window.cmEarly=(()=>{try{const sig=cmSig();const measured=[...document.querySelectorAll('[data-cm-measure]')].map(e=>e.getBoundingClientRect().width);return {sig,laidOut:measured.length>0&&measured.every(w=>w>0)};}catch(e){return {error:cmFailure(e)};}})();
"#;

const MAIN: &str = r#"
const cmBound=(p,label)=>Promise.race([p,new Promise((_,r)=>setTimeout(()=>r(Error(label+' timed out')),T.limit))]);
let cmCount=0;
function cmExact(d,v){let n=0;for(let i=0;i<d.length;i++){if(d[i]!==0){n++;if(d[i]!==v)return false;}}return n>=d.length/2;}
async function cmAudio(){
  const a=new OfflineAudioContext(1,1024,44100),k=a.createConstantSource();k.offset.value=0.5;k.connect(a.destination);k.start();
  const exact=cmExact((await a.startRendering()).getChannelData(0),0.5);
  const b=new OfflineAudioContext(1,4410,44100),o=b.createOscillator(),m=b.createDynamicsCompressor();
  o.type='triangle';o.frequency.value=1000;m.threshold.value=-50;m.knee.value=40;m.ratio.value=12;m.attack.value=0;m.release.value=0.25;
  o.connect(m);m.connect(b.destination);o.start(0);
  const e=(await b.startRendering()).getChannelData(0);
  return {exact,hash:cmHash(new Uint8Array(e.buffer,e.byteOffset,e.byteLength))};
}
function cmWebgl(){
  try{
    const c=document.createElement('canvas');c.width=c.height=4;
    const g=c.getContext('webgl',{antialias:false,preserveDrawingBuffer:true});if(!g)return null;
    const e=g.getExtension('WEBGL_debug_renderer_info');
    const r={vendor:String(g.getParameter(e?e.UNMASKED_VENDOR_WEBGL:g.VENDOR)),renderer:String(g.getParameter(e?e.UNMASKED_RENDERER_WEBGL:g.RENDERER))};
    g.clearColor(120/255,134/255,200/255,1);g.clear(g.COLOR_BUFFER_BIT);
    const p=new Uint8Array(64);g.readPixels(0,0,4,4,g.RGBA,g.UNSIGNED_BYTE,p);let exact=true;
    for(let i=0;i<p.length;i+=4)if(p[i]!==120||p[i+1]!==134||p[i+2]!==200||p[i+3]!==255){exact=false;break;}
    r.exact=exact;const lose=g.getExtension('WEBGL_lose_context');if(lose)lose.loseContext();return r;
  }catch(e){return {error:cmFailure(e)};}
}
const cmLayout=()=>[...document.querySelectorAll('[data-cm-measure]')].map(e=>Math.round(e.getBoundingClientRect().width*64));
const cmModule=s=>URL.createObjectURL(new Blob([s],{type:'text/javascript'}));
async function cmWorklet(){
  const a=new OfflineAudioContext(1,1024,44100);await a.audioWorklet.addModule(cmModule(T.audio));
  const n=new AudioWorkletNode(a,'cm-half'),k=a.createConstantSource();k.offset.value=0.5;k.connect(n);n.connect(a.destination);k.start();
  return {exact:cmExact((await a.startRendering()).getChannelData(0),0.25)};
}
async function cmService(){
  const scope=T.base+'sw/'+T.token+'.'+(++cmCount)+'/';
  const r=await navigator.serviceWorker.register(scope+'sw.js',{scope});
  const w=r.installing||r.waiting||r.active;
  await new Promise(ok=>{const check=()=>{if(w.state==='activated'||w.state==='redundant')ok();};w.addEventListener('statechange',check);check();});
  const reply=await new Promise(ok=>{const c=new MessageChannel();c.port1.onmessage=e=>ok(e.data);w.postMessage('report',[c.port2]);});
  await r.unregister();
  return reply;
}
function cmWorker(shared){
  return new Promise((ok,bad)=>{
    if(!shared){const w=new Worker(T.base+'worker.js');w.onmessage=e=>{w.terminate();ok(e.data);};w.onerror=()=>bad(Error('dedicated worker failed'));return;}
    const s=new SharedWorker(T.base+'shared.js',{name:T.token+'.'+(++cmCount)});
    s.port.onmessage=e=>{s.port.close();ok(e.data);};s.onerror=()=>bad(Error('shared worker failed'));s.port.start();
  });
}
async function cmRealms(){
  const realms=[],run=async(kind,f)=>{try{realms.push(Object.assign({kind},await cmBound(f(),kind)));}catch(e){realms.push({kind,error:cmFailure(e)});}};
  const tasks=[run('window',async()=>({secure:isSecureContext,sig:cmSig(),audio:await cmAudio(),webgl:cmWebgl(),layout:cmLayout()})),run('dedicated',()=>cmWorker(false))];
  if(T.shared)tasks.push(run('shared',()=>cmWorker(true)));
  if(T.secure){
    tasks.push(run('audio_worklet',cmWorklet));
    tasks.push(run('paint_worklet',async()=>{await CSS.paintWorklet.addModule(cmModule(T.paint));return {loaded:true};}));
    tasks.push(run('service',cmService));
  }
  await Promise.all(tasks);
  return realms;
}
const cmFrames=T.frames.map((src,i)=>new Promise(ok=>{
  const f=document.createElement('iframe');f.src=src;f.title='cm stress frame '+i;
  const on=e=>{if(e.source===f.contentWindow&&e.data&&e.data.cmStress){clearTimeout(timer);removeEventListener('message',on);ok(e.data.cmStress);}};
  const timer=setTimeout(()=>{removeEventListener('message',on);ok({missing:true,src});},T.limit+5000);
  addEventListener('message',on);document.getElementById('cm-frames').append(f);
}));
const cmReport=(async()=>{
  const realms=await cmRealms();
  const fonts=await cmBound(Promise.all(T.fonts.map(f=>document.fonts.load('16px '+f).then(l=>l.length>0&&l.every(x=>x.status==='loaded')?'loaded':'error',()=>'error'))),'fonts').catch(()=>['timeout']);
  const frames=await Promise.all(cmFrames);
  return {role:T.role,token:T.token,href:location.href,origin:location.origin,secure:isSecureContext,visibility:document.visibilityState,early:window.cmEarly,realms,fonts,frames};
})();
const cmPublish=p=>p.then(r=>{window.cmStressResult='CMOK:'+JSON.stringify(r);},e=>{window.cmStressResult='CMERR:'+cmFailure(e);});
if(T.role==='frame')cmReport.then(r=>parent.postMessage({cmStress:r},'*'),()=>{});
else cmPublish(cmReport);
"#;

const TEXT: &str = "Claude Manager renderer startup: the quick brown fox jumps over the lazy dog";

pub(super) fn document(
    role: Role,
    token: &str,
    nonce: &str,
    frames: &[String],
    fonts: usize,
) -> String {
    let families = &WEB_FONTS[..fonts.min(WEB_FONTS.len())];
    let faces: String = families
        .iter()
        .enumerate()
        .map(|(index, family)| {
            format!(
                "@font-face{{font-family:{family};src:url(/{nonce}/font/{index}) format(\"truetype\");font-display:{}}}",
                if index == 0 { "block" } else { "swap" }
            )
        })
        .collect();
    let config = json!({
        "role": role.name(),
        "token": token,
        "base": format!("/{nonce}/"),
        "frames": frames,
        "fonts": families,
        "shared": role != Role::Frame,
        "secure": role == Role::Secure,
        "audio": AUDIO_WORKLET,
        "paint": PAINT_WORKLET,
        "limit": 20000,
    })
    .to_string()
    .replace('<', "\\u003c");
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>cm-stress {token}</title><style>{faces}
body{{margin:8px;font:16px serif}}.cm-w0{{font-family:{first},serif}}.cm-w1{{font-family:{second},sans-serif}}
.cm-s{{font-family:Helvetica,Arial,sans-serif}}.cm-m{{font-family:monospace}}[data-cm-measure]{{white-space:nowrap}}
iframe{{width:240px;height:120px;border:0}}.cm-paint{{width:48px;height:16px;background-image:paint(cm-stripes)}}
</style></head><body>
<p class="cm-w0">{TEXT} 0123456789 &#937;&#233; &#28450;&#23383;</p>
<p><span class="cm-s" data-cm-measure>{TEXT} &#937;&#956;&#941;&#947;&#945;</span></p>
<script>{SIGNATURE}{EARLY}</script>
<p class="cm-w1">{TEXT} ABCDEFGHIJKLMNOPQRSTUVWXYZ</p>
<p><span class="cm-m" data-cm-measure>{TEXT} 0123456789</span></p>
<p>{TEXT}. {TEXT}. {TEXT}.</p>
<div class="cm-paint"></div><div id="cm-frames"></div>
<script>const T={config};{MAIN}</script>
</body></html>"#,
        first = families.first().copied().unwrap_or("serif"),
        second = families.get(1).copied().unwrap_or("sans-serif"),
    )
}

pub(super) fn worker(shared: bool) -> String {
    let deliver = if shared {
        "onconnect=e=>e.ports[0].postMessage(cmEarly);"
    } else {
        "postMessage(cmEarly);"
    };
    format!(
        "{SIGNATURE}let cmEarly;try{{cmEarly={{secure:self.isSecureContext,origin:self.origin,sig:cmSig()}};}}catch(e){{cmEarly={{error:cmFailure(e)}};}}{deliver}"
    )
}

pub(super) fn service_worker() -> String {
    format!(
        r#"{SIGNATURE}let cmEarly;try{{cmEarly={{secure:self.isSecureContext,origin:self.origin,sig:cmSig()}};}}catch(e){{cmEarly={{error:cmFailure(e)}};}}
self.addEventListener('install',()=>self.skipWaiting());
self.addEventListener('message',e=>{{const p=e.ports[0];if(!p)return;let late=null;try{{late=cmSig();}}catch(x){{}}p.postMessage(Object.assign({{late}},cmEarly));}});"#
    )
}

// Worklet modules load from blob: URLs the page makes: module scripts fetched from the
// host.cm.localhost local-service origin never reach the fixture site (the shipped core too).
pub(super) const AUDIO_WORKLET: &str = "registerProcessor('cm-half',class extends AudioWorkletProcessor{process(inputs,outputs){const input=inputs[0],output=outputs[0];for(let c=0;c<output.length;c++){const source=input[c]||input[0];if(!source)continue;const target=output[c];for(let i=0;i<target.length;i++)target[i]=source[i]*0.5;}return true;}});";

pub(super) const PAINT_WORKLET: &str = "registerPaint('cm-stripes',class{paint(ctx,size){ctx.fillStyle='rgb(120,134,200)';ctx.fillRect(0,0,size.width,size.height);ctx.fillStyle='rgb(10,20,30)';for(let x=0;x<size.width;x+=6)ctx.fillRect(x,0,3,size.height);}});";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_results_are_decoded_from_the_official_reply() {
        let report = r#"CMOK:{"role":"top","realms":[{"a":"b\"c"}]}"#;
        let reply = format!(
            "Script ran on page and returned:\n```json\n{}\n```",
            serde_json::to_string(report).unwrap()
        );
        assert_eq!(published_result(&reply), report);
        assert_eq!(
            published_result("returned:\n\"CMERR:shared worker failed\""),
            "CMERR:shared worker failed"
        );
        assert_eq!(published_result("returned:\nnull"), "returned:\nnull");
        assert_eq!(published_result(report), report);
    }

    #[test]
    fn documents_lay_out_static_text_before_any_script() {
        let page = document(Role::Top, "w1-t0", "cm-stress-1", &[], 2);
        let first_script = page.find("<script>").unwrap();
        assert!(page[..first_script].contains("class=\"cm-w0\""));
        assert!(page[..first_script].contains("data-cm-measure"));
        assert!(page.contains("@font-face{font-family:CmStressWeb1;src:url(/cm-stress-1/font/1)"));
        assert_eq!(page.matches("<script>").count(), 2);
    }

    #[test]
    fn embedded_configuration_cannot_close_its_script() {
        let frames = ["http://93.184.216.35:1/</script><b>".to_owned()];
        let page = document(Role::Secure, "w1-s", "n", &frames, 0);
        let script = page.rsplit("<script>").next().unwrap();
        assert_eq!(script.matches("</script>").count(), 1);
        assert!(page.contains("\"secure\":true"));
        assert!(!page.contains("@font-face"));
    }

    #[test]
    fn tokens_and_roles_are_bounded() {
        assert!(is_token("w12-t1.f3"));
        for token in ["", "W1", "a/b", "a b", &"a".repeat(49)] {
            assert!(!is_token(token), "{token}");
        }
        for role in [Role::Top, Role::Popup, Role::Frame, Role::Secure] {
            assert_eq!(Role::parse(role.name()), Some(role));
            assert!(role.realms().starts_with(&["window", "dedicated"]));
        }
        assert!(Role::parse("other").is_none());
    }
}
