(async () => {
  const sample = __CM_FINGERPRINT_SAMPLE__;
  const options = __CM_FINGERPRINT_OPTIONS__;
  const bounded = async (operation, cleanup = () => {}) => {
    let timer;
    try {
      const value = await Promise.race([operation(), new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error("fingerprint realm timeout")), 27000);
      })]);
      return { status: "executed", value };
    } catch (failure) {
      return { status: "failed", error: { name: failure?.name || "Error", message: String(failure?.message || failure).slice(0, 160) } };
    } finally {
      clearTimeout(timer);
      cleanup();
    }
  };
  const realms = {};
  const mainTask = bounded(() => sample(options));
  const iframe = globalThis.__cmFingerprintActivatedFrame || document.createElement("iframe");
  if (!iframe.isConnected) {
    iframe.setAttribute("title", "Dedicated same-origin fingerprint fixture");
    iframe.src = "about:blank";
    document.body.append(iframe);
  }
  const iframeTask = bounded(() => iframe.contentWindow.eval(
    "(" + sample.toString() + ")(" + JSON.stringify(options) + ")"), () => {
    iframe.remove(); delete globalThis.__cmFingerprintActivatedFrame;
  });
  const workerSource = "const sample=" + sample.toString() + ";sample(" + JSON.stringify(options) +
    ").then(value=>postMessage({value}),()=>postMessage({error:true}));";
  const workerUrl = URL.createObjectURL(new Blob([workerSource], { type: "text/javascript" }));
  let worker;
  const dedicatedTask = bounded(() => new Promise((resolve, reject) => {
    worker = new Worker(workerUrl);
    worker.onmessage = (event) => event.data.error ? reject(Error("DedicatedWorker probe failed")) : resolve(event.data.value);
    worker.onerror = () => reject(Error("DedicatedWorker execution failed"));
  }), () => { worker?.terminate(); URL.revokeObjectURL(workerUrl); });
  const sharedSource = "const sample=" + sample.toString() + ";onconnect=event=>{" +
    "const port=event.ports[0];sample(" + JSON.stringify(options) +
    ").then(value=>{port.postMessage({value});port.close();close();},()=>{port.postMessage({error:true});port.close();close();});};";
  const sharedUrl = URL.createObjectURL(new Blob([sharedSource], { type: "text/javascript" }));
  let shared;
  const sharedTask = bounded(() => new Promise((resolve, reject) => {
    shared = new SharedWorker(sharedUrl);
    shared.port.onmessage = (event) => event.data.error ? reject(Error("SharedWorker probe failed")) : resolve(event.data.value);
    shared.onerror = () => reject(Error("SharedWorker execution failed"));
    shared.port.start();
  }), () => { shared?.port.close(); URL.revokeObjectURL(sharedUrl); });
  [realms.main, realms.iframe, realms.dedicated, realms.shared] = await Promise.all([
    mainTask, iframeTask, dedicatedTask, sharedTask,
  ]);
  realms.service = { status: "not_verified", reason: "requires_exact_same_origin_service_worker_source_and_activation_hook" };
  realms.oopif = { status: "not_verified", reason: "requires_cross_site_target_and_CDP_process_attestation" };
  return {
    version: 1, modes: options, realms,
    active: {
      localFonts: { status: "not_verified", reason: options.fonts ? "requires_test_only_permission_grant" : "not_opted_in" },
      remoteFont: { status: "not_verified", reason: options.fonts ? "requires_exact_owned_font_Fetch_fulfill_hook" : "not_opted_in" },
      mediaCapture: { status: "not_verified", reason: options.media ? "native_fake_device_attestation_unavailable" : "not_opted_in" },
      nativeScreenEvents: { status: "not_verified", reason: "requires_native_resize_fullscreen_and_input_driver" },
    },
  };
})()
