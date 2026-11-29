(async function accountRenderingProbe(options = {}) {
  const timeout = async (promise, ms, label) => {
    let timer;
    try {
      return await Promise.race([
        promise,
        new Promise((_, reject) => { timer = setTimeout(() => reject(Error(`${label} timeout`)), ms); }),
      ]);
    } finally {
      clearTimeout(timer);
    }
  };
  const hash = async (value) => {
    const bytes = typeof value === "string" ? new TextEncoder().encode(value) : value;
    return [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))]
      .map((byte) => byte.toString(16).padStart(2, "0")).join("");
  };
  const error = (value) => ({ name: value?.name || "Error", message: String(value?.message || value).slice(0, 160) });
  const finite = (values) => values.every(Number.isFinite);
  const rect = (value) => Object.fromEntries(["x", "y", "width", "height", "top", "right", "bottom", "left"].map((key) => [key, value[key]]));
  const primary = (language) => String(language).replaceAll("_", "-").toLowerCase().split("-")[0];
  const output = {
    context: options.context || (typeof document === "object" ? "document" : "worker"),
    language: navigator.language,
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    fontPolicy: {},
    media: { captureExecuted: false },
    speech: { speakExecuted: false },
  };
  const samples = [
    ["latin", "Account browser test 123"],
    ["traditionalChinese", "繁體中文測試漢字"],
    ["japanese", "日本語ひらがなカタカナ"],
    ["arabic", "اختبار المتصفح العربية"],
    ["devanagari", "देवनागरी परीक्षण"],
    ["emoji", "😀🌍🚲"],
  ];
  const canvas = typeof document === "object" ? document.createElement("canvas") : new OffscreenCanvas(320, 100);
  canvas.width = 320;
  canvas.height = 100;
  const context = canvas.getContext("2d");
  if (!context) throw Error("Canvas 2D unavailable");
  const measure = (font, text) => {
    context.font = font;
    const value = context.measureText(text);
    return Object.fromEntries(["width", "actualBoundingBoxLeft", "actualBoundingBoxRight", "actualBoundingBoxAscent", "actualBoundingBoxDescent"].map((key) => [key, value[key]]));
  };
  output.textMetrics = samples.map(([language, text]) => {
    const metrics = measure("24px sans-serif", text);
    return { language, metrics, finite: finite(Object.values(metrics)), positiveWidth: metrics.width > 0 };
  });
  const glyphCanvas = typeof document === "object" ? document.createElement("canvas") : new OffscreenCanvas(64, 64);
  glyphCanvas.width = 64;
  glyphCanvas.height = 64;
  const glyphContext = glyphCanvas.getContext("2d");
  if (!glyphContext) throw Error("System font glyph canvas unavailable");
  const glyphs = [];
  for (const text of ["繁", "瀏", "帳", "漢"]) {
    glyphContext.clearRect(0, 0, 64, 64);
    glyphContext.font = "40px system-ui";
    glyphContext.fillStyle = "#213747";
    glyphContext.fillText(text, 4, 50);
    const pixels = glyphContext.getImageData(0, 0, 64, 64).data;
    let inkPixels = 0;
    for (let index = 3; index < pixels.length; index += 4) if (pixels[index] > 0) inkPixels++;
    glyphs.push({ text, inkPixels, pixels: await hash(pixels) });
  }
  output.systemCjkGlyphs = { font: "40px system-ui", samples: glyphs };
  output.fontPolicy.optionalMeasurements = ["Avenir", "Baskerville", "Futura", "Optima", "Papyrus"].map((family) => ({
    family,
    metrics: measure(`24px "${family}", monospace`, "mmmmmmmmmmlli 0123456789"),
  }));
  output.fontPolicy.optionalMeasurementsHash = await hash(JSON.stringify(output.fontPolicy.optionalMeasurements));
  if (typeof document !== "object") {
    if (options.fontUrl) {
      const url = new URL(options.fontUrl, location.href);
      if (url.origin !== location.origin || url.protocol !== "https:" || !url.pathname.startsWith("/__cm_fingerprint/")) {
        throw Error("Expected an exact owned same-origin HTTPS worker font fixture");
      }
      const fixture = new FontFace("CM Owned Font Fixture", `url("${url.href}")`);
      const value = "Account browser test 123";
      const before = measure("24px monospace", value);
      try {
        await timeout(fixture.load(), 8000, "worker web font");
        globalThis.fonts.add(fixture);
        const metrics = measure('24px "CM Owned Font Fixture", monospace', value);
        output.fontPolicy.webFont = { executed: true, loaded: fixture.status === "loaded", changedFromFallback: Math.abs(before.width - metrics.width) > 0.01, width: metrics.width };
      } catch (failure) {
        output.fontPolicy.webFont = { executed: true, loaded: false, error: error(failure),
          response: performance.getEntriesByName(url.href).map((entry) => ({
            status: Number(entry.responseStatus || 0), encodedBytes: entry.encodedBodySize,
            decodedBytes: entry.decodedBodySize,
          })) };
      } finally {
        globalThis.fonts.delete(fixture);
      }
    } else {
      output.fontPolicy.webFont = { executed: false };
    }
    output.dom = { executed: false, reason: "not_exposed_in_worker" };
    output.speech.supported = false;
    output.media.supported = false;
    return output;
  }

  const container = document.createElement("div");
  container.style.cssText = "position:fixed;left:20px;top:20px;opacity:0;pointer-events:none;contain:layout style;";
  document.documentElement.append(container);
  try {
    const element = document.createElement("span");
    element.style.cssText = "display:inline-block;font:24px Arial;white-space:pre;";
    element.textContent = "Account browser test 123";
    container.append(element);
    const range = document.createRange();
    range.selectNode(element);
    const elementRect = rect(element.getBoundingClientRect());
    const rangeRect = rect(range.getBoundingClientRect());
    const clientRect = rect(element.getClientRects()[0]);
    output.dom = {
      executed: true,
      element: elementRect,
      range: rangeRect,
      client: clientRect,
      rectArithmeticConsistent: Math.abs(elementRect.x + elementRect.width - elementRect.right) < 0.0001 && Math.abs(elementRect.y + elementRect.height - elementRect.bottom) < 0.0001,
      elementAndRangeConsistent: ["x", "y", "width", "height"].every((key) => Math.abs(elementRect[key] - rangeRect[key]) < 0.05),
      elementAndClientConsistent: ["x", "y", "width", "height"].every((key) => Math.abs(elementRect[key] - clientRect[key]) < 0.0001),
      canvas: measure("24px Arial", element.textContent),
    };
    output.dom.canvasAndLayoutConsistent = Math.abs(output.dom.canvas.width - elementRect.width) <= 1;
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    const text = document.createElementNS(svg.namespaceURI, "text");
    text.setAttribute("x", "0");
    text.setAttribute("y", "30");
    text.setAttribute("style", "font:24px Arial");
    text.textContent = element.textContent;
    svg.append(text);
    container.append(svg);
    const length = text.getComputedTextLength();
    const substring = text.getSubStringLength(0, text.getNumberOfChars());
    const bounds = text.getBBox();
    output.svg = {
      bbox: { x: bounds.x, y: bounds.y, width: bounds.width, height: bounds.height },
      length,
      substring,
      finite: finite([bounds.x, bounds.y, bounds.width, bounds.height, length, substring]),
      lengthConsistent: Math.abs(length - substring) < 0.05,
      canvasConsistent: Math.abs(length - output.dom.canvas.width) <= 1,
    };

    if (options.fontUrl) {
      const url = new URL(options.fontUrl, location.href);
      if (url.origin !== location.origin || url.protocol !== "https:" || !url.pathname.startsWith("/__cm_fingerprint/")) {
        throw Error("Expected an exact owned same-origin HTTPS font fixture");
      }
      const fixture = new FontFace("CM Owned Font Fixture", `url("${url.href}")`);
      const before = measure("24px monospace", element.textContent);
      try {
        await timeout(fixture.load(), 8000, "web font");
        document.fonts.add(fixture);
        element.style.fontFamily = '"CM Owned Font Fixture", monospace';
        text.style.fontFamily = '"CM Owned Font Fixture", monospace';
        const metrics = measure('24px "CM Owned Font Fixture", monospace', element.textContent);
        const layoutWidth = element.getBoundingClientRect().width;
        output.fontPolicy.webFont = {
          executed: true,
          loaded: fixture.status === "loaded",
          changedFromFallback: Math.abs(before.width - metrics.width) > 0.01,
          width: metrics.width,
          layoutWidth,
          svgWidth: text.getComputedTextLength(),
          canvasAndLayoutConsistent: Math.abs(metrics.width - layoutWidth) <= 1,
          canvasAndSvgConsistent: Math.abs(metrics.width - text.getComputedTextLength()) <= 1,
        };
      } catch (failure) {
        output.fontPolicy.webFont = { executed: true, loaded: false, error: error(failure),
          response: performance.getEntriesByName(url.href).map((entry) => ({
            status: Number(entry.responseStatus || 0), encodedBytes: entry.encodedBodySize,
            decodedBytes: entry.decodedBodySize,
          })) };
      } finally {
        document.fonts.delete(fixture);
      }
    } else {
      output.fontPolicy.webFont = { executed: false };
    }
  } finally {
    container.remove();
  }

  if (options.localFonts === true) {
    try {
      const fonts = await timeout(queryLocalFonts(), 10000, "local fonts");
      const names = fonts.map((font) => ({ postscriptName: font.postscriptName, family: font.family, fullName: font.fullName, style: font.style }));
      output.fontPolicy.localFonts = { executed: true, count: fonts.length, namesHash: await hash(JSON.stringify(names)), names };
      const sample = fonts.find((font) => ["ArialMT", "TimesNewRomanPSMT"].includes(font.postscriptName));
      if (sample && options.localFontBlob === true) {
        const blob = await timeout(sample.blob(), 8000, "font blob");
        if (blob.size > 8 * 1024 * 1024) throw Error("Fixture font blob exceeded bound");
        output.fontPolicy.localFonts.blob = { postscriptName: sample.postscriptName, size: blob.size, hash: await hash(await blob.arrayBuffer()) };
      }
    } catch (failure) {
      output.fontPolicy.localFonts = { executed: true, error: error(failure) };
    }
  }

  output.speech.supported = typeof speechSynthesis === "object";
  if (output.speech.supported) {
    let voices = speechSynthesis.getVoices();
    if (!voices.length) {
      voices = await new Promise((resolve) => {
        const stop = () => { clearTimeout(timer); speechSynthesis.removeEventListener("voiceschanged", changed); };
        const changed = () => { const next = speechSynthesis.getVoices(); if (next.length) { stop(); resolve(next); } };
        const timer = setTimeout(() => { stop(); resolve(speechSynthesis.getVoices()); }, 8000);
        speechSynthesis.addEventListener("voiceschanged", changed);
      });
    }
    output.speech.voices = voices.map((voice) => ({ name: voice.name, uri: voice.voiceURI, language: voice.lang, local: voice.localService, default: voice.default }));
    output.speech.hash = await hash(JSON.stringify(output.speech.voices));
    output.speech.allLocal = voices.every((voice) => voice.localService);
    output.speech.aliasesValid = voices.every((voice) => /^Voice [a-z0-9-]+ [a-f0-9]{16}$/.test(voice.name) && /^urn:voice:[a-z0-9-]+:[a-f0-9]{16}$/.test(voice.voiceURI));
    const defaults = voices.filter((voice) => voice.default);
    const languageAvailable = voices.some((voice) => primary(voice.lang) === primary(navigator.language));
    output.speech.defaultLanguageConsistent = defaults.length <= 1 && (!languageAvailable || defaults.length === 1 && primary(defaults[0].lang) === primary(navigator.language));
    if (options.speak === true && options.dedicatedFixture === true) {
      output.speech.speakExecuted = true;
      output.speech.speak = await new Promise((resolve) => {
        const utterance = new SpeechSynthesisUtterance("Account browser speech test.");
        const events = [];
        let settled = false;
        utterance.volume = 0;
        utterance.lang = navigator.language;
        utterance.voice = defaults[0] || voices.find((voice) => primary(voice.lang) === primary(navigator.language)) || null;
        const finish = (result) => { if (settled) return; settled = true; clearTimeout(timer); resolve({ ...result, events }); };
        utterance.onstart = () => events.push("start");
        utterance.onend = () => { events.push("end"); finish({ outcome: "ended" }); };
        utterance.onerror = (event) => { events.push("error"); finish({ outcome: "error", error: event.error }); };
        const timer = setTimeout(() => { finish({ outcome: "timeout" }); speechSynthesis.cancel(); }, 10000);
        speechSynthesis.speak(utterance);
      });
    }
  }

  output.media.supported = typeof navigator.mediaDevices?.enumerateDevices === "function";
  if (output.media.supported) {
    try {
      const devices = await timeout(navigator.mediaDevices.enumerateDevices(), 8000, "media enumeration");
      output.media.devices = devices.map((device) => ({ id: device.deviceId, group: device.groupId, kind: device.kind, label: device.label }));
      const repeated = await timeout(navigator.mediaDevices.enumerateDevices(), 8000, "repeated media enumeration");
      const memberships = (values) => values.map((device) => [device.kind, device.deviceId, device.groupId]).sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
      output.media.groupsStableWithinDocument = JSON.stringify(memberships(devices)) === JSON.stringify(memberships(repeated));
      output.media.labelsValid = devices.every((device) => !device.label || /^(Camera|Microphone|Speaker) [a-f0-9]{16}$/.test(device.label));
      output.media.hash = await hash(JSON.stringify(output.media.devices));
      if (options.fakeMedia === true && options.dedicatedFixture === true && options.fakeMediaAttested === true) {
        output.media.captureExecuted = true;
        output.media.captures = [];
        for (const kind of ["audioinput", "videoinput"]) {
          const selected = devices.find((device) => device.kind === kind && device.deviceId && !["default", "communications"].includes(device.deviceId));
          if (!selected) { output.media.captures.push({ kind, executed: false }); continue; }
          const constraints = kind === "audioinput" ? { audio: { deviceId: { exact: selected.deviceId } }, video: false } : { audio: false, video: { deviceId: { exact: selected.deviceId } } };
          let stream;
          let expired = false;
          const pending = navigator.mediaDevices.getUserMedia(constraints);
          pending.then((value) => { if (expired) value.getTracks().forEach((track) => track.stop()); }, () => {});
          try {
            stream = await timeout(pending, 8000, "fake media capture");
            const track = stream.getTracks()[0];
            const settings = track.getSettings();
            output.media.captures.push({ kind, executed: true, idMatches: settings.deviceId === selected.deviceId, groupMatches: settings.groupId === selected.groupId, labelMatches: track.label === selected.label, label: track.label, live: track.readyState === "live" });
          } catch (failure) {
            output.media.captures.push({ kind, executed: true, error: error(failure) });
          } finally {
            expired = true;
            stream?.getTracks().forEach((track) => track.stop());
          }
        }
      }
    } catch (failure) {
      output.media.error = error(failure);
    }
  }
  return output;
})
