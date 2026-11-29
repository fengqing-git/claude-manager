async function sample(overrides = {}) {
  const options = { ...__CM_DEFAULT_OPTIONS__, ...overrides };
  __CM_DEVICE_SOURCE__
  const rendering = __CM_RENDERING_SOURCE__;
  const canvasReadback = __CM_CANVAS_SOURCE__;
  const audioReadback = __CM_AUDIO_SOURCE__;
  __CM_SCREEN_SOURCE__
  const device = await globalThis.cmAccountDeviceProbe();
  const documentRealm = typeof document === "object";
  const nativeScreenObservation = documentRealm && typeof globalThis.cmAccountScreenProbe === "function"
    ? { executed: true, value: await globalThis.cmAccountScreenProbe() }
    : { executed: false, reason: documentRealm ? "probe_not_available" : "not_exposed_in_worker" };
  const result = {
    realm: {
      globalType: globalThis.constructor.name,
      document: documentRealm,
      embedded: documentRealm ? window !== window.top : false,
      secure: isSecureContext,
      origin: globalThis.origin,
      locationOrigin: location.origin,
      userActivation: documentRealm ? {
        active: navigator.userActivation.isActive,
        hasBeenActive: navigator.userActivation.hasBeenActive,
      } : null,
    },
    device,
    rendering: { executed: false, reason: "not_opted_in" },
    screen: nativeScreenObservation,
    readback: {
      kind: "cm-native-readback-v2",
      canvas: await canvasReadback(),
      hdrCanvas: await canvasReadback({ hdr: true }),
      audio: await audioReadback(),
    },
  };
  if (options.fonts || options.speech || options.media) {
    try {
    result.rendering = await rendering({
      context: documentRealm ? "document" : "worker", dedicatedFixture: true,
      fonts: options.fonts, speech: options.speech, media: options.media,
      speak: options.speech && overrides.speak !== false,
      localFonts: options.fonts === true && options.localFonts === true,
      localFontBlob: options.fonts === true && options.localFontBlob === true,
      fontUrl: options.fonts === true ? options.fontUrl : undefined,
      fakeMedia: options.media === true && options.fakeMediaAttested === true,
      fakeMediaAttested: options.fakeMediaAttested === true,
    });
    result.rendering.executed = true;
    } catch (failure) {
      result.rendering = { executed: false, error: {
        name: String(failure?.name || "Error").slice(0, 80),
        message: String(failure?.message || failure).slice(0, 160),
      } };
    }
  }
  return result;
}
