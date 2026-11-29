"""Mocked JS contract/cleanup checks; these cannot establish native permission acceptance."""

import json
from pathlib import Path
import shutil
import subprocess
import unittest

HARNESS = r"""
const fs=require('node:fs');
const source=fs.readFileSync(process.argv[1],'utf8'),mode=process.argv[2];
const counts={capture:0,denied:0,framesClosed:0,cancel:0,release:0,removed:0};
let id=0,failCancel=mode==='cancel_error';
class Permission extends EventTarget {
  constructor(){super();this.state='granted'}
  removeEventListener(...args){counts.removed++;return super.removeEventListener(...args)}
}
const permissions={camera:new Permission(),microphone:new Permission()};
const allTracks=[],allReaders=[];
class Track extends EventTarget {
  constructor(kind,constraints){super();this.kind=kind;this.id=kind+'-'+(++id);this.readyState='live';this.constraints=constraints;this.stops=0;allTracks.push(this)}
  stop(){this.stops++;this.readyState='ended'}
  getSettings(){return this.kind==='audio'?{sampleRate:48000,channelCount:1,sampleSize:16,latency:.01,
    echoCancellation:this.constraints.echoCancellation.exact,autoGainControl:this.constraints.autoGainControl.exact,
    noiseSuppression:this.constraints.noiseSuppression.exact}:{width:640,height:480,frameRate:30,aspectRatio:4/3}}
  getConstraints(){return this.constraints}
}
const navigatorMock={mediaDevices:{async getUserMedia(constraints){
  counts.capture++;
  if(mode==='late_start_abort')await new Promise(resolve=>setTimeout(resolve,20));
  if(Object.values(permissions).some(status=>status.state==='denied')){counts.denied++;throw new DOMException('mock denied','NotAllowedError')}
  const tracks=[];
  if(constraints.audio)tracks.push(new Track('audio',constraints.audio));
  if(constraints.video)tracks.push(new Track('video',constraints.video));
  return {getTracks:()=>tracks,getAudioTracks:()=>tracks.filter(t=>t.kind==='audio'),getVideoTracks:()=>tracks.filter(t=>t.kind==='video')};
}},permissions:{query:async({name})=>permissions[name]}};
Object.defineProperty(globalThis,'navigator',{value:navigatorMock,configurable:true});
Object.defineProperty(globalThis,'origin',{value:'https://example.com',configurable:true});
class Reader {
  constructor(track){this.track=track;this.index=0;this.cancelled=false;this.released=false;allReaders.push(this)}
  async read(){
    if(this.cancelled||this.track.readyState==='ended')return{done:true};
    const audio=this.track.kind==='audio',index=this.index++;
    const frame=audio?{sampleRate:48000,numberOfChannels:1,numberOfFrames:480,timestamp:index*10000,duration:10000,
      format:'f32-planar',copyTo(target){for(let i=0;i<target.length;i++)target[i]=(i%120)<60?.2:0}}:
      {codedWidth:640,codedHeight:480,displayWidth:640,displayHeight:480,timestamp:Math.round(index*1e6/30),duration:33333,
       format:'I420',colorSpace:{toJSON:()=>({primaries:'bt709',transfer:'iec61966-2-1',matrix:'bt709',fullRange:true})}};
    frame.close=()=>{counts.framesClosed++};return{done:false,value:frame};
  }
  async cancel(){counts.cancel++;this.cancelled=true;if(failCancel){failCancel=false;throw Error('mock cancel failure')}}
  releaseLock(){counts.release++;this.released=true}
}
globalThis.MediaStreamTrackProcessor=class {constructor({track}){this.readable={getReader:()=>new Reader(track)}}};
const gate={nonce:'c'.repeat(32),stage:'starting'};globalThis.__cmNativeMediaGate=gate;
const audio={sampleRate:{exact:48000},channelCount:{exact:1},echoCancellation:{exact:false},autoGainControl:{exact:false},noiseSuppression:{exact:false}};
const video={width:{exact:640},height:{exact:480},frameRate:{exact:30}};
const wait=async(stage)=>{const limit=Date.now()+2000;while(gate.stage!==stage){if(Date.now()>limit)throw Error('mock gate timeout');await new Promise(setImmediate)}};
(async()=>{
  if(mode==='unattested'){
    const value=await eval(source)({fakeMediaAttested:false});
    console.log(JSON.stringify({value,counts}));return;
  }
  const marker='  let stream, reader;';
  if(source.split(marker).length!==2)throw Error('private helper marker changed');
  const helpers=await eval(source.replace(marker,'  return {processedAudio,lifecycle,streams};\n'+marker))({fakeMediaAttested:true,lifecycleNonce:gate.nonce});
  if(mode==='abort_then_start'||mode==='late_start_abort'){
    if(mode==='abort_then_start')gate.abort();
    const pending=helpers.processedAudio(audio,true).then(value=>({value}),error=>({error:{name:error.name,message:error.message}}));
    if(mode==='late_start_abort')gate.abort();
    const result=await pending;
    console.log(JSON.stringify({result,counts,remaining:helpers.streams.size,tracks:allTracks.map(t=>t.readyState)}));return;
  }
  if(mode==='processed'){
    const enabled=await helpers.processedAudio(audio,true),remote=await helpers.processedAudio(audio,'remote-only');
    console.log(JSON.stringify({enabled,remote,counts,remaining:helpers.streams.size,tracks:allTracks.map(t=>({state:t.readyState,stops:t.stops}))}));return;
  }
  const pending=helpers.lifecycle(video,audio).then(value=>({value}),error=>({error:{name:error.name,message:error.message}}));
  await wait('revoke_ready');
  const beforeStops=allTracks.map(t=>t.stops),beforeReady=JSON.parse(JSON.stringify(gate.ready));
  if(mode==='abort'){
    gate.abort();const result=await pending;
    console.log(JSON.stringify({result,beforeStops,counts,remaining:helpers.streams.size,tracks:allTracks.map(t=>t.readyState)}));return;
  }
  let nonceRejected=false;try{gate.resume('wrong',gate.stage)}catch{nonceRejected=true}
  for(const status of Object.values(permissions)){status.state='denied';status.dispatchEvent(new Event('change'))}
  for(const track of allTracks){track.readyState='ended';track.dispatchEvent(new Event('ended'))}
  gate.resume(gate.nonce,'revoke_ready');
  await wait('restore_ready');
  const stopsAtRevocation=allTracks.map(t=>t.stops),revokedReady=JSON.parse(JSON.stringify(gate.ready));
  for(const status of Object.values(permissions)){status.state='granted';status.dispatchEvent(new Event('change'))}
  gate.resume(gate.nonce,'restore_ready');
  const result=await pending;
  console.log(JSON.stringify({result,beforeStops,beforeReady,stopsAtRevocation,revokedReady,nonceRejected,
    counts,remaining:helpers.streams.size,tracks:allTracks.map(t=>t.readyState),readers:allReaders.map(r=>({cancelled:r.cancelled,released:r.released}))}));
})().catch(error=>{console.error(error);process.exitCode=1});
"""


class MediaProbeContractTests(unittest.TestCase):
    def run_probe(self, mode):
        node = shutil.which("node")
        self.assertIsNotNone(node)
        path = Path(__file__).resolve().parents[1] / "media/renderer/probe.js"
        result = subprocess.run([node, "-e", HARNESS, str(path), mode],
                                text=True, capture_output=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertLess(len(result.stdout.encode()), 1024**2)
        return json.loads(result.stdout)

    def test_unattested_probe_never_starts_capture(self):
        result = self.run_probe("unattested")
        self.assertEqual(result["counts"]["capture"], 0)
        self.assertEqual(result["value"]["status"], "not_requested")

    def test_processed_requests_are_exact_and_cleanup_reaches_actual_mock_reader_eof(self):
        result = self.run_probe("processed")
        for name, echo in (("enabled", True), ("remote", "remote-only")):
            item = result[name]
            self.assertEqual(item["constraints"]["echoCancellation"], {"exact": echo})
            self.assertTrue(item["settings"]["autoGainControl"])
            self.assertTrue(item["settings"]["noiseSuppression"])
            self.assertEqual(len(item["audioFrames"]["frames"]), 64)
            self.assertEqual(len(item["audioFrames"]["frames"][0]["pcmBase64"]), 2560)
            self.assertEqual(item["stop"], {"trackState": "ended", "readableDone": True, "drainedFrames": 0})
        self.assertEqual(result["remaining"], 0)
        self.assertEqual((result["counts"]["cancel"], result["counts"]["release"]), (2, 2))

    def test_lifecycle_waits_for_controller_and_preserves_untrusted_mock_event_flags(self):
        result = self.run_probe("lifecycle")
        value = result["result"]["value"]
        self.assertEqual(result["beforeStops"], [0, 0])
        self.assertEqual(result["stopsAtRevocation"], [0, 0])
        self.assertTrue(result["nonceRejected"])
        self.assertEqual(result["beforeReady"]["permissions"], {"camera": "granted", "microphone": "granted"})
        self.assertEqual(result["revokedReady"]["permissions"], {"camera": "denied", "microphone": "denied"})
        self.assertEqual(value["revoked"]["value"]["deniedCapture"]["error"]["name"], "NotAllowedError")
        self.assertTrue(all(event["trusted"] is False for event in value["permissionEvents"]))
        self.assertTrue(all(event["trusted"] is False for event in value["revoked"]["value"]["ended"]))
        self.assertEqual(result["tracks"], ["ended"] * 4)
        self.assertEqual(result["remaining"], 0)
        self.assertTrue(all(reader == {"cancelled": True, "released": True} for reader in result["readers"]))

    def test_aborted_gate_stops_capture_and_cancels_readers(self):
        result = self.run_probe("abort")
        self.assertIn("aborted", result["result"]["error"]["message"])
        self.assertEqual(result["tracks"], ["ended", "ended"])
        self.assertEqual(result["remaining"], 0)
        self.assertEqual((result["counts"]["cancel"], result["counts"]["release"]), (2, 2))

    def test_queued_video_frames_are_closed_before_wall_clock_measurement(self):
        result = self.run_probe("lifecycle")
        value = result["result"]["value"]
        for phase, count in ((value["before"], 2), (value["recovered"]["value"], 4)):
            frames = phase["videoFrames"]
            self.assertEqual(len(frames), count)
            self.assertEqual(frames[0]["timestamp"], round(1000000 / 30))
        self.assertEqual(result["counts"]["framesClosed"], 80)
        self.assertEqual(result["remaining"], 0)

    def test_one_cancel_failure_does_not_skip_other_readers_or_listener_cleanup(self):
        result = self.run_probe("cancel_error")
        self.assertEqual(result["result"]["error"]["message"], "mock cancel failure")
        self.assertEqual(result["tracks"], ["ended"] * 4)
        self.assertEqual(result["remaining"], 0)
        self.assertEqual((result["counts"]["cancel"], result["counts"]["release"], result["counts"]["removed"]), (4, 4, 2))

    def test_aborted_gate_cannot_reopen_capture(self):
        result = self.run_probe("abort_then_start")
        self.assertIn("aborted", result["result"]["error"]["message"])
        self.assertEqual(result["counts"]["capture"], 0)
        self.assertEqual(result["remaining"], 0)

    def test_late_capture_completion_after_abort_is_stopped_without_a_reader(self):
        result = self.run_probe("late_start_abort")
        self.assertIn("aborted", result["result"]["error"]["message"])
        self.assertEqual(result["counts"]["capture"], 1)
        self.assertEqual(result["counts"]["cancel"], 0)
        self.assertEqual(result["remaining"], 0)
        self.assertEqual(result["tracks"], ["ended"])


if __name__ == "__main__":
    unittest.main()
