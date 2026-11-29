(async function accountCaptureProbe(options = {}) {
  const output = { kind: "cm-account-capture-v1", version: 1, requiresNativeAttestation: true,
    status: "not_requested" };
  if (options.fakeMediaAttested !== true) return output;
  if (!navigator.mediaDevices?.getUserMedia) {
    output.status = "not_exposed";
    return output;
  }
  const errorValue = (error) => ({ name: String(error?.name || "Error").slice(0, 80),
    message: String(error?.message || error).slice(0, 160),
    ...(error?.constraint ? { constraint: String(error.constraint).slice(0, 80) } : {}) });
  const expires = performance.now() + 24000;
  const deadline = async (promise, label) => {
    let timer;
    try {
      return await Promise.race([promise, new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error(`${label} timeout`)),
          Math.max(1, Math.min(6000, expires - performance.now())));
      })]);
    } finally { clearTimeout(timer); }
  };
  const devices = async () => (await navigator.mediaDevices.enumerateDevices())
    .map(({ kind, deviceId, groupId, label }) => ({ kind, deviceId, groupId, label }));
  const run = async (operation) => {
    try { return { status: "fulfilled", value: await deadline(operation(), "Capture operation") }; }
    catch (error) { return { status: "rejected", error: errorValue(error) }; }
  };
  const encodedPng = (bytes) => {
    if (!(bytes instanceof Uint8Array) || bytes.length <= 0 || bytes.length > 524288)
      throw Error("Owned capture PNG exceeded the bound");
    const chunks = [];
    for (let offset = 0; offset < bytes.length; offset += 3072)
      chunks.push(btoa(String.fromCharCode(...bytes.subarray(offset, offset + 3072))));
    return { encoding: "base64", byteLength: bytes.length, chunks };
  };
  const capturedPixels = async (frame) => {
    if (frame.format !== "I420" || frame.codedWidth !== 640 || frame.codedHeight !== 480)
      throw Error("Adapted frame is not native 640x480 I420");
    const rect = frame.visibleRect;
    if (!rect || rect.x !== 0 || rect.y !== 0 || rect.width !== 640 || rect.height !== 480)
      throw Error("Adapted frame has an unexpected visible rectangle");
    const allocationSize = frame.allocationSize();
    if (!Number.isSafeInteger(allocationSize) || allocationSize <= 0 || allocationSize > 460800)
      throw Error("I420 frame allocation exceeded the bound");
    const bytes = new Uint8Array(allocationSize);
    const layouts = await deadline(frame.copyTo(bytes), "Native I420 frame copy");
    if (layouts.length !== 3) throw Error("Native I420 copy returned an unexpected layout");
    const rgbOptions = { format: "RGBA", colorSpace: "srgb" };
    const rgbSize = frame.allocationSize(rgbOptions);
    if (!Number.isSafeInteger(rgbSize) || rgbSize <= 0 || rgbSize > 1228800)
      throw Error("RGBA frame allocation exceeded the bound");
    const rgba = new Uint8Array(rgbSize);
    const rgbLayouts = await deadline(frame.copyTo(rgba, rgbOptions), "Native RGBA frame copy");
    if (rgbLayouts.length !== 1) throw Error("Native RGBA copy returned an unexpected layout");
    const layout = rgbLayouts[0];
    const points = [];
    for (let row = 0; row < 4; row++) for (let col = 0; col < 4; col++) {
      const x = [8, 32, 608, 632][col], y = [8, 32, 448, 472][row];
      const offset = layout.offset + y * layout.stride + x * 4;
      if (!Number.isSafeInteger(offset) || offset < 0 || offset + 4 > rgba.length)
        throw Error("Native RGBA sample exceeded its layout");
      points.push({ x, y, rgba: [...rgba.subarray(offset, offset + 4)] });
    }
    return { source: "VideoFrame.copyTo", format: frame.format, width: 640, height: 480,
      visibleRect: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
      allocationSize, layouts: layouts.map(({ offset, stride }) => ({ offset, stride })), bytes: [...bytes],
      rgbSamples: { source: "VideoFrame.copyTo", format: "RGBA", colorSpace: "srgb",
        allocationSize: rgbSize, layout: { offset: layout.offset, stride: layout.stride }, points } };
  };
  const stoppedReader = async (track, source, maximum) => {
    track.stop();
    let drainedFrames = 0;
    for (let index = 0; index < maximum; index++) {
      const item = await deadline(source.read(), "Stopped capture readable");
      if (item.done) return { trackState: track.readyState, readableDone: true, drainedFrames };
      item.value?.close(); drainedFrames++;
    }
    throw Error("Stopped capture readable did not close within the drain bound");
  };
  const streams = new Set();
  const gate = globalThis.__cmNativeMediaGate;
  let abortWait, aborted = false;
  if (gate?.nonce === options.lifecycleNonce) gate.abort = () => {
    aborted = true;
    for (const value of streams) for (const track of value.getTracks()) track.stop();
    abortWait?.(Error("Private native media lifecycle aborted"));
  };
  const start = async (constraints) => {
    if (aborted || performance.now() >= expires) throw Error("Native capture budget ended or was aborted");
    let waiting = true;
    const pending = navigator.mediaDevices.getUserMedia(constraints);
    pending.then((value) => { if (!waiting || aborted) for (const track of value.getTracks()) track.stop(); }, () => {});
    try {
      const value = await deadline(pending, "Native capture start");
      if (aborted) { for (const track of value.getTracks()) track.stop(); throw Error("Native capture was aborted"); }
      streams.add(value); return value;
    }
    finally { waiting = false; }
  };
  const closeStream = (value) => {
    for (const track of value?.getTracks() || []) track.stop();
    streams.delete(value);
  };
  const audioBlocks = async (source, count) => {
    const frames = [];
    for (let index = 0; index < count; index++) {
      const item = await deadline(source.read(), "Actual audio block");
      if (item.done || !item.value) throw Error("Actual audio ended without a block");
      const frame = item.value;
      try {
        if (frame.numberOfFrames !== 480 || frame.numberOfChannels !== 1)
          throw Error(`Actual audio block format differs: rate=${frame.sampleRate} channels=${frame.numberOfChannels} frames=${frame.numberOfFrames} format=${String(frame.format).slice(0, 24)}`);
        const data = new Float32Array(480);
        frame.copyTo(data, { planeIndex: 0, format: "f32-planar" });
        let binary = "";
        for (const byte of new Uint8Array(data.buffer)) binary += String.fromCharCode(byte);
        frames.push({ sampleRate: frame.sampleRate, numberOfChannels: frame.numberOfChannels,
          numberOfFrames: frame.numberOfFrames, timestamp: frame.timestamp, duration: frame.duration,
          format: frame.format, observedAt: performance.now(), pcmBase64: btoa(binary) });
      } finally { frame.close(); }
    }
    return { source: "AudioData.from.MediaStreamTrackProcessor", frames };
  };
  const videoBlocks = async (source, count) => {
    await videoWarmup(source);
    const frames = [];
    for (let index = 0; index < count; index++) {
      const item = await deadline(source.read(), "Recovered video frame");
      if (item.done || !item.value) throw Error("Recovered camera ended without a frame");
      const frame = item.value;
      try { frames.push({ codedWidth: frame.codedWidth, codedHeight: frame.codedHeight,
        displayWidth: frame.displayWidth, displayHeight: frame.displayHeight, timestamp: frame.timestamp,
        duration: frame.duration, format: frame.format, observedAt: performance.now(), colorSpace: frame.colorSpace?.toJSON() || null }); }
      finally { frame.close(); }
    }
    return frames;
  };
  const videoWarmup = async (source) => {
    // Discard the queued frame before measuring capture cadence with the reader clock.
    const item = await deadline(source.read(), "Camera reader warmup");
    if (item.done || !item.value) throw Error("Camera reader ended during warmup");
    item.value.close();
  };
  const naturalEOF = async (source, maximum) => {
    let drainedFrames = 0;
    for (let index = 0; index < maximum; index++) {
      const item = await deadline(source.read(), "Revoked native readable");
      if (item.done) return { readableDone: true, drainedFrames };
      item.value?.close(); drainedFrames++;
    }
    throw Error("Permission revocation did not close the native readable");
  };
  const handshake = async (stage, ready) => {
    if (!gate || gate.nonce !== options.lifecycleNonce || typeof gate.nonce !== "string")
      throw Error("Native lifecycle gate is missing");
    gate.ready = ready; gate.stage = stage;
    try {
      await deadline(new Promise((resolve, reject) => {
        abortWait = reject;
        gate.resume = (nonce, expected) => {
          if (nonce !== gate.nonce || expected !== stage) throw Error("Native lifecycle continuation differs");
          resolve();
        };
      }), "Native permission continuation");
    } finally { gate.resume = null; abortWait = null; }
  };
  const processedAudio = async (audio, echo) => {
    let value, source;
    try {
      const constraints = { ...audio, echoCancellation: { exact: echo },
        autoGainControl: { exact: true }, noiseSuppression: { exact: true } };
      value = await start({ audio: constraints, video: false });
      const track = value.getAudioTracks()[0];
      source = new MediaStreamTrackProcessor({ track }).readable.getReader();
      const result = { settings: track.getSettings(), constraints: track.getConstraints(),
        audioFrames: await audioBlocks(source, 64) };
      result.stop = await stoppedReader(track, source, 32);
      return result;
    } finally {
      closeStream(value);
      if (source) { await deadline(source.cancel(), "Processed audio cleanup"); source.releaseLock(); }
    }
  };
  const lifecycle = async (video, audio) => {
    const statuses = {};
    const events = [], ended = [], listeners = [];
    const readers = [];
    let active, restored;
    const permissionStates = () => Object.fromEntries(Object.entries(statuses).map(([name, value]) => [name, value.state]));
    const snapshot = (value) => ({ origin: globalThis.origin, permissions: permissionStates(),
      tracks: value.getTracks().map((track) => ({ id: track.id, kind: track.kind, state: track.readyState })) });
    const read = (track) => { const value = new MediaStreamTrackProcessor({ track }).readable.getReader(); readers.push(value); return value; };
    const waitState = async (operation) => {
      const limit = Math.min(expires, performance.now() + 6000);
      while (!operation()) {
        if (aborted || performance.now() >= limit) throw Error("Native permission state wait expired");
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
    };
    try {
      for (const name of ["camera", "microphone"]) {
        const status = await navigator.permissions.query({ name }); statuses[name] = status;
        const listener = (event) => events.push({ permission: name, state: status.state, trusted: event.isTrusted, observedAt: performance.now() });
        status.addEventListener("change", listener); listeners.push([status, listener]);
      }
      active = await start({ video, audio });
      for (const track of active.getTracks()) track.addEventListener("ended", (event) =>
        ended.push({ id: track.id, kind: track.kind, state: track.readyState, trusted: event.isTrusted, observedAt: performance.now() }), { once: true });
      const audioReader = read(active.getAudioTracks()[0]), videoReader = read(active.getVideoTracks()[0]);
      const before = { audioFrames: await audioBlocks(audioReader, 8), videoFrames: await videoBlocks(videoReader, 2),
        settings: { audio: active.getAudioTracks()[0].getSettings(), video: active.getVideoTracks()[0].getSettings() }, state: snapshot(active) };
      await handshake("revoke_ready", before.state);
      const revoked = await run(async () => {
        await deadline(waitState(() => active.getTracks().every((track) => track.readyState === "ended") && ended.length === 2), "Native ended events");
        const audioEOF = await naturalEOF(audioReader, 32), videoEOF = await naturalEOF(videoReader, 4);
        const deniedCapture = await run(async () => { const attempt = await start({ audio: true, video: true }); closeStream(attempt); return { unexpectedCapture: true }; });
        return { state: snapshot(active), audioEOF, videoEOF, deniedCapture, ended: [...ended] };
      });
      const deniedState = snapshot(active);
      await handshake("restore_ready", deniedState);
      const recovered = await run(async () => {
        await deadline(waitState(() => Object.values(statuses).every((status) => status.state === "granted")), "Granted native permissions");
        restored = await start({ video, audio });
        const ar = read(restored.getAudioTracks()[0]), vr = read(restored.getVideoTracks()[0]);
        return { audioFrames: await audioBlocks(ar, 64), videoFrames: await videoBlocks(vr, 4),
          settings: { audio: restored.getAudioTracks()[0].getSettings(), video: restored.getVideoTracks()[0].getSettings() }, state: snapshot(restored) };
      });
      return { before, revoked, restoreReady: deniedState, recovered, permissionEvents: events };
    } finally {
      closeStream(active); closeStream(restored);
      let cleanupError;
      for (const source of readers) {
        try { await deadline(source.cancel(), "Lifecycle reader cleanup"); }
        catch (error) { cleanupError ||= error; }
        finally { source.releaseLock(); }
      }
      for (const [status, listener] of listeners) status.removeEventListener("change", listener);
      if (cleanupError) throw cleanupError;
    }
  };
  let stream, reader;
  let changed = 0;
  const onChange = () => { changed++; };
  navigator.mediaDevices.addEventListener("devicechange", onChange);
  try {
    output.before = await devices();
    const videoDevice = output.before.find((item) => item.kind === "videoinput");
    const audioDevice = output.before.find((item) => item.kind === "audioinput");
    const video = { width: { exact: 640 }, height: { exact: 480 }, frameRate: { exact: 30 },
      ...(videoDevice?.deviceId ? { deviceId: { exact: videoDevice.deviceId } } : {}) };
    const audio = { sampleRate: { exact: 48000 }, channelCount: { exact: 1 },
      echoCancellation: { exact: false }, autoGainControl: { exact: false }, noiseSuppression: { exact: false },
      ...(audioDevice?.deviceId ? { deviceId: { exact: audioDevice.deviceId } } : {}) };
    stream = await start({ video, audio });
    output.after = await devices();
    output.inputCapabilities = (await navigator.mediaDevices.enumerateDevices())
      .filter((device) => device.kind === "audioinput" || device.kind === "videoinput")
      .map((device) => ({ kind: device.kind, deviceId: device.deviceId,
        capabilities: device.getCapabilities() }));
    const videoTrack = stream.getVideoTracks()[0];
    const audioTrack = stream.getAudioTracks()[0];
    output.tracks = stream.getTracks().map((track) => ({ kind: track.kind, label: track.label,
      settings: track.getSettings(), capabilities: track.getCapabilities(), constraints: track.getConstraints() }));
    output.applyExact = await run(async () => {
      await videoTrack.applyConstraints(video);
      await audioTrack.applyConstraints(audio);
      return { video: videoTrack.getSettings(), audio: audioTrack.getSettings() };
    });
    output.incompatibleExact = await run(() => videoTrack.applyConstraints({ width: { exact: 1280 } }));
    output.incompatibleAudio = await run(() => audioTrack.applyConstraints({ sampleRate: { exact: 44100 } }));
    output.ideal = await run(async () => {
      await videoTrack.applyConstraints({ width: { ideal: 1920 }, height: { ideal: 1080 }, frameRate: { ideal: 60 } });
      await audioTrack.applyConstraints({ sampleRate: { ideal: 44100 }, channelCount: { ideal: 2 } });
      return { video: videoTrack.getSettings(), audio: audioTrack.getSettings() };
    });
    if (typeof MediaStreamTrackProcessor === "function") {
      output.frameSource = "MediaStreamTrackProcessor";
      output.frames = await run(async () => {
        const clone = videoTrack.clone();
        try {
          const processor = new MediaStreamTrackProcessor({ track: clone });
          reader = processor.readable.getReader();
          await videoWarmup(reader);
          const values = [];
          for (let index = 0; index < 8; index++) {
            const item = await deadline(reader.read(), "Adapted video frame");
            if (item.done || !item.value) throw Error("Video processor ended without a frame");
            const frame = item.value;
            try {
              const value = { codedWidth: frame.codedWidth, codedHeight: frame.codedHeight,
                displayWidth: frame.displayWidth, displayHeight: frame.displayHeight,
                timestamp: frame.timestamp, duration: frame.duration, format: frame.format,
                observedAt: performance.now(), colorSpace: frame.colorSpace?.toJSON() || null };
              if (index === 0) value.pixels = await capturedPixels(frame);
              values.push(value);
            } finally { frame.close(); }
          }
          return values;
        } finally {
          clone.stop();
          if (reader) {
            try { output.videoStop = await stoppedReader(clone, reader, 4); }
            catch (error) { output.videoStop = { status: "rejected", error: errorValue(error) }; }
            finally { await deadline(reader.cancel(), "Video processor cancel"); reader.releaseLock(); reader = null; }
          }
        }
      });
      output.audioFrames = await run(async () => {
        const clone = audioTrack.clone();
        let audioReader;
        try {
          const processor = new MediaStreamTrackProcessor({ track: clone });
          audioReader = processor.readable.getReader();
          const frames = [];
          for (let index = 0; index < 96; index++) {
            const item = await deadline(audioReader.read(), "Adapted audio frame");
            if (item.done || !item.value) throw Error("Audio processor ended without a frame");
            const frame = item.value;
            try {
              if (!(frame.numberOfFrames > 0 && frame.numberOfFrames <= 8192)) throw Error("AudioData frame bound exceeded");
              const data = new Float32Array(frame.numberOfFrames);
              frame.copyTo(data, { planeIndex: 0, format: "f32-planar" });
              frames.push({ sampleRate: frame.sampleRate, numberOfChannels: frame.numberOfChannels,
                numberOfFrames: frame.numberOfFrames, timestamp: frame.timestamp, duration: frame.duration,
                format: frame.format, observedAt: performance.now(), samples: [...new Uint8Array(data.buffer)] });
            } finally { frame.close(); }
          }
          return { source: "AudioData.from.MediaStreamTrackProcessor", frames };
        } finally {
          clone.stop();
          if (audioReader) {
            try { output.audioStop = await stoppedReader(clone, audioReader, 32); }
            catch (error) { output.audioStop = { status: "rejected", error: errorValue(error) }; }
            finally { await deadline(audioReader.cancel(), "Audio processor cancel"); audioReader.releaseLock(); }
          }
        }
      });
    } else {
      output.frames = { status: "not_exposed" };
      output.audioFrames = { status: "not_exposed" };
    }
    if (typeof ImageCapture === "function") {
      output.photo = await run(async () => {
        const capture = new ImageCapture(videoTrack);
        const capabilities = await capture.getPhotoCapabilities();
        const settings = await capture.getPhotoSettings();
        const grabbed = await capture.grabFrame();
        const frame = { width: grabbed.width, height: grabbed.height };
        grabbed.close();
        const blob = await capture.takePhoto({ imageWidth: 640, imageHeight: 480, fillLightMode: "off" });
        if (blob.size > 524288) throw Error("Owned capture PNG exceeded the bound");
        const decoded = await createImageBitmap(blob);
        const photo = { type: blob.type, bytes: blob.size, width: decoded.width, height: decoded.height,
          png: encodedPng(new Uint8Array(await blob.arrayBuffer())) };
        decoded.close();
        const range = (value) => value ? { min: value.min, max: value.max, step: value.step } : null;
        return { capabilities: { imageWidth: range(capabilities.imageWidth), imageHeight: range(capabilities.imageHeight),
          redEyeReduction: capabilities.redEyeReduction, fillLightMode: [...capabilities.fillLightMode] },
          settings, frame, photo };
      });
      output.invalidPhoto = await run(() => new ImageCapture(videoTrack).takePhoto({ imageWidth: 1280 }));
      output.unsupportedPtz = await run(() => videoTrack.applyConstraints({ zoom: { exact: 2 } }));
    } else { output.photo = { status: "not_exposed" }; }
    output.afterSettings = { video: videoTrack.getSettings(), audio: audioTrack.getSettings() };
    if (typeof MediaStreamTrackProcessor === "function") {
      output.processedAudio = { enabled: await run(() => processedAudio(audio, true)),
        remoteOnly: audioTrack.getCapabilities().echoCancellation?.includes("remote-only")
          ? await run(() => processedAudio(audio, "remote-only")) : { status: "not_supported" } };
      output.afterSettings = { video: videoTrack.getSettings(), audio: audioTrack.getSettings() };
      output.devicechangeBeforeLifecycle = changed;
      output.permissionLifecycle = options.lifecycleNonce ? await run(() => lifecycle(video, audio)) : { status: "not_requested" };
    } else {
      output.devicechangeBeforeLifecycle = changed;
      output.processedAudio = { enabled: { status: "not_exposed" }, remoteOnly: { status: "not_exposed" } };
      output.permissionLifecycle = { status: "not_exposed" };
    }
    output.status = "executed";
  } catch (error) {
    output.status = "error"; output.error = errorValue(error);
  } finally {
    if (reader) {
      try { await deadline(reader.cancel(), "Capture cleanup"); } catch (error) { output.cleanupError = errorValue(error); }
      reader.releaseLock();
    }
    for (const value of streams) closeStream(value);
    output.stopped = (stream?.getTracks() || []).map((track) => ({ kind: track.kind, state: track.readyState }));
    output.devicechangeCount = changed;
    navigator.mediaDevices.removeEventListener("devicechange", onChange);
  }
  return output;
})
