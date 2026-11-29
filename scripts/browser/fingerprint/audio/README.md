# Native WebAudio analyser readbacks

The four RealtimeAnalyser getters apply an account projection to their private
analysis values. Float and byte frequency getters use the same protected linear
magnitude before decibel conversion. Float and byte time-domain getters use the
same protected float before the existing native byte conversion. This applies
to the analyser's offline and realtime contexts without changing its input ring
buffer, FFT smoothing state, playback bus, or arbitrary user-created AudioBuffers.

`AccountAudioReadback` derives deterministic domain-separated masks for time and
frequency. It preserves sign and exponent, changing at most the two lowest
mantissa bits of finite normal float32 values. Silence, subnormals, infinity and
NaN retain their bits. Prefix reads agree and repeat protection is idempotent.
The existing OfflineAudio completion projection remains unchanged.

Byte quantization can discard sub-byte differences. A byte-only signature is
therefore not promised unique for every account or signal; byte getters must
remain consistent with the protected float and native conversion. No fake byte
noise is added to force uniqueness. Sample rate, clock/latency metadata and
correct playback remain native and are not claimed as extra identity domains.

`probe.js` is an async function expression and does not request microphone
permission. Its offline graph pauses at a fixed frame to sample a triangle
signal before completing rendering. Its realtime graph uses a constant 0.125
source with zero gain after the analyser, resumes, and suspends before sampling.
The driver must provide normal native user activation if autoplay requires it.
It must require `framesAdvanced=true`, suspended state and a nonzero expected
signal, rather than treating a never-started silent graph as success.
It then sets the same source to zero and checks a separately reported
`silenceAnalysis` without changing the downstream mute.

The schema `cm-audio-readback-v2` contains raw bytes for the four getters,
repeated samples, and five-element untouched suffix canaries. Offline rendered
buffer hash/prefix/copyFromChannel allow independent consistency checks. All
started sources are stopped and disconnected and realtime contexts are closed;
timeouts/errors remain explicit. Worker globals without AudioContext report
`not_exposed` instead of fabricating an execution result.

Three C++ tests verify mask stability, account/domain separation, prefix and
byte-conversion pairing, idempotence, and exact special-value/unmanaged behavior.
These helpers are not a substitute for real browser and actual signal tests.
