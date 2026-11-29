(async function accountAudioReadbackProbe() {
  const output = { kind: "cm-audio-readback-v2" };
  const failure = (value) => ({ name: String(value?.name || "Error").slice(0, 80),
    message: String(value?.message || value).slice(0, 160) });
  const deadline = async (promise, label) => {
    let timer;
    try {
      return await Promise.race([promise, new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error(`${label} timeout`)), 4000);
      })]);
    } finally { clearTimeout(timer); }
  };
  const bytes = (array) => [...new Uint8Array(array.buffer, array.byteOffset, array.byteLength)];
  const digest = async (array) => [...new Uint8Array(await crypto.subtle.digest("SHA-256",
    new Uint8Array(array.buffer, array.byteOffset, array.byteLength)))]
    .map((value) => value.toString(16).padStart(2, "0")).join("");
  const snapshot = (analyser) => {
    const read = () => {
      const time = new Float32Array(analyser.fftSize + 5).fill(12345);
      const byteTime = new Uint8Array(time.length).fill(0xa5);
      const frequency = new Float32Array(analyser.frequencyBinCount + 5).fill(12345);
      const byteFrequency = new Uint8Array(frequency.length).fill(0xa5);
      analyser.getFloatTimeDomainData(time);
      analyser.getByteTimeDomainData(byteTime);
      analyser.getFloatFrequencyData(frequency);
      analyser.getByteFrequencyData(byteFrequency);
      return { time: bytes(time), byteTime: bytes(byteTime), frequency: bytes(frequency),
        byteFrequency: bytes(byteFrequency) };
    };
    return { fftSize: analyser.fftSize, frequencyBinCount: analyser.frequencyBinCount,
      minDecibels: analyser.minDecibels, maxDecibels: analyser.maxDecibels,
      smoothing: analyser.smoothingTimeConstant, first: read(), repeated: read() };
  };
  const connect = (context, constant) => {
    const source = constant ? context.createConstantSource() : context.createOscillator();
    if (constant) source.offset.value = 0.125;
    else { source.type = "triangle"; source.frequency.value = 997; }
    const analyser = context.createAnalyser();
    analyser.fftSize = 128;
    analyser.smoothingTimeConstant = 0;
    analyser.minDecibels = -100;
    analyser.maxDecibels = -30;
    const gain = context.createGain();
    gain.gain.value = constant ? 0 : 0.125;
    source.connect(analyser);
    analyser.connect(gain);
    gain.connect(context.destination);
    source.start();
    return { source, analyser, gain };
  };
  if (typeof OfflineAudioContext !== "function") {
    output.offline = { status: "not_exposed" };
  } else {
    let graph;
    let context;
    try {
      context = new OfflineAudioContext(1, 4096, 44100);
      graph = connect(context, false);
      const suspended = context.suspend(2048 / 44100);
      const rendered = context.startRendering();
      rendered.catch(() => {});
      await deadline(suspended, "Offline analysis suspension");
      const analysis = snapshot(graph.analyser);
      await deadline(context.resume(), "Offline rendering resume");
      const buffer = await deadline(rendered, "Offline rendering");
      const data = buffer.getChannelData(0);
      output.offline = { status: "executed", sampleRate: buffer.sampleRate,
        length: buffer.length, analysis, rendered: { sha256: await digest(data),
          prefix: bytes(data.subarray(0, 128)), channelCopy: bytes((() => {
            const copy = new Float32Array(128);
            buffer.copyFromChannel(copy, 0);
            return copy;
          })()) } };
    } catch (error) { output.offline = { status: "error", error: failure(error) }; }
    finally {
      try { graph?.source.stop(); } catch (_) {}
      graph?.source.disconnect();
      graph?.analyser.disconnect();
      graph?.gain.disconnect();
      if (context?.state === "suspended") {
        try { await deadline(context.resume(), "Offline cleanup resume"); }
        catch (error) { output.offline.cleanupError = failure(error); }
      }
    }
  }
  if (typeof AudioContext !== "function") {
    output.realtime = { status: "not_exposed" };
  } else {
    let context;
    let graph;
    try {
      context = new AudioContext({ sampleRate: 44100 });
      graph = connect(context, true);
      await deadline(context.resume(), "Muted realtime context resume");
      await new Promise((resolve) => setTimeout(resolve, 80));
      const framesAdvanced = context.currentTime > 0;
      await deadline(context.suspend(), "Realtime analysis suspension");
      output.realtime = { status: "executed", state: context.state,
        source: "constant-0.125-muted-after-analyser", framesAdvanced,
        sampleRate: context.sampleRate,
        analysis: snapshot(graph.analyser) };
      graph.source.offset.value = 0;
      await deadline(context.resume(), "Realtime silence resume");
      await new Promise((resolve) => setTimeout(resolve, 80));
      await deadline(context.suspend(), "Realtime silence suspension");
      output.realtime.silenceAnalysis = snapshot(graph.analyser);
    } catch (error) { output.realtime = { status: "error", error: failure(error) }; }
    finally {
      try { graph?.source.stop(); } catch (_) {}
      graph?.source.disconnect();
      graph?.analyser.disconnect();
      graph?.gain.disconnect();
      if (context && context.state !== "closed") {
        try { await deadline(context.close(), "Realtime context close"); } catch (error) {
          output.realtime.cleanupError = failure(error);
        }
      }
    }
  }
  return output;
})
