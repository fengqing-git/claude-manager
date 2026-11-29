(async function accountCanvasTransferProbe(options = {}) {
  const output = { kind: "cm-canvas-transfer-v1", version: 1,
    realm: typeof document === "object" ? "window" : "worker", cases: {} };
  const expires = performance.now() + 24000;
  const failure = (error) => ({ name: String(error?.name || "Error").slice(0, 80),
    message: String(error?.message || error).slice(0, 160) });
  const bounded = async (promise) => {
    let timer;
    try { return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error("Canvas transfer probe timeout")),
        Math.max(1, Math.min(5000, expires - performance.now())));
    })]); } finally { clearTimeout(timer); }
  };
  const run = async (operation) => {
    try { return { status: "fulfilled", value: await bounded(operation()) }; }
    catch (error) { return { status: "rejected", error: failure(error) }; }
  };
  const makeBitmap = async (...args) => {
    let accepting = true;
    const pending = createImageBitmap(...args);
    pending.then((bitmap) => { if (!accepting) bitmap.close(); }, () => {});
    try { return await bounded(pending); } finally { accepting = false; }
  };
  const rectangle = (rect) => rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
  const read = async (frame, copyOptions) => {
    const size = frame.allocationSize(copyOptions);
    if (!Number.isSafeInteger(size) || size <= 0 || size > 16384) throw Error("Frame readback exceeded bound");
    const bytes = new Uint8Array(size);
    const layout = await bounded(frame.copyTo(bytes, copyOptions));
    return { allocationSize: size, layouts: layout.map(({ offset, stride }) => ({ offset, stride })), bytes: [...bytes] };
  };
  const halfSurface = (width, height) => {
    if (typeof Float16Array !== "function" || typeof OffscreenCanvas !== "function")
      throw Error("Standard float16 Canvas readback is unavailable");
    if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) || width <= 0 || height <= 0 ||
        width > 16 || height > 8 || width * height * 8 > 1024)
      throw Error("HDR frame Canvas geometry exceeded its bound");
    const value = new OffscreenCanvas(width, height);
    const ctx = value.getContext("2d", { alpha: true, colorSpace: "display-p3", colorType: "float16" });
    const attributes = ctx?.getContextAttributes();
    if (!ctx || attributes?.colorSpace !== "display-p3" || attributes?.colorType !== "float16") {
      value.width = 0;
      throw Error("Requested display-p3 float16 Canvas backing was not provided");
    }
    return { value, ctx, attributes, width, height };
  };
  const halfRead = (item) => {
    const data = item.ctx.getImageData(0, 0, item.width, item.height,
      { colorSpace: "display-p3", pixelFormat: "rgba-float16" });
    if (!(data.data instanceof Float16Array) || data.pixelFormat !== "rgba-float16" ||
        data.colorSpace !== "display-p3" || data.width !== item.width || data.height !== item.height ||
        data.data.byteLength !== item.width * item.height * 8)
      throw Error("Actual HDR Canvas readback is not bounded native Float16Array");
    return { attributes: item.attributes, width: data.width, height: data.height, colorSpace: data.colorSpace,
      pixelFormat: data.pixelFormat, type: data.data.constructor.name,
      bytes: [...new Uint8Array(data.data.buffer, data.data.byteOffset, data.data.byteLength)] };
  };
  const halfFrame = (frame) => {
    const item = halfSurface(frame.displayWidth, frame.displayHeight);
    try {
      item.ctx.globalCompositeOperation = "copy"; item.ctx.imageSmoothingEnabled = false;
      item.ctx.drawImage(frame, 0, 0);
      return { source: "CanvasRenderingContext2D.drawImage(VideoFrame)", ...halfRead(item) };
    } finally { item.value.width = 0; }
  };
  const halfCarrier = () => {
    const item = halfSurface(16, 8);
    try {
      const values = new Float16Array(16 * 8 * 4).fill(1);
      const data = new ImageData(values, 16, 8, { colorSpace: "display-p3", pixelFormat: "rgba-float16" });
      const before = [...new Uint8Array(values.buffer)];
      item.ctx.putImageData(data, 0, 0);
      return { source: "ImageData.putImageData.getImageData", input: { width: data.width, height: data.height,
        colorSpace: data.colorSpace, pixelFormat: data.pixelFormat, type: values.constructor.name,
        before, after: [...new Uint8Array(values.buffer)] }, ...halfRead(item) };
    } finally { item.value.width = 0; }
  };
  const inspect = async (frame, hdr = false) => {
    try {
      const result = { format: frame.format, codedWidth: frame.codedWidth, codedHeight: frame.codedHeight,
        visibleRect: rectangle(frame.visibleRect), displayWidth: frame.displayWidth, displayHeight: frame.displayHeight,
        timestamp: frame.timestamp, duration: frame.duration, colorSpace: frame.colorSpace.toJSON() };
      result.native = await run(() => read(frame, {}));
      result.rgba = await run(() => read(frame, { format: "RGBA", colorSpace: "srgb" }));
      result.p3 = await run(() => read(frame, { format: "RGBA", colorSpace: "display-p3" }));
      const rect = frame.visibleRect;
      if (rect && rect.width >= 8 && rect.height >= 4)
        result.crop = await run(() => read(frame, { format: "RGBA", colorSpace: "srgb",
          rect: { x: rect.x + 2, y: rect.y + 1, width: 4, height: 2 } }));
      if (hdr && result.format === null) result.hdrCanvas = await run(() => halfFrame(frame));
      return result;
    } finally { frame.close(); }
  };
  const canvas = (kind, alpha, hdr = false, supplied) => {
    const value = supplied || (kind === "html" ? document.createElement("canvas") : new OffscreenCanvas(16, 8));
    value.width = 16; value.height = 8;
    const ctx = value.getContext("2d", { alpha, colorSpace: hdr ? "display-p3" : "srgb", colorType: hdr ? "float16" : "unorm8" });
    if (!ctx) throw Error("Requested Canvas context is unavailable");
    return { value, ctx, attributes: ctx.getContextAttributes(), kind, alpha, hdr };
  };
  const paint = (item) => {
    item.ctx.clearRect(0, 0, 16, 8);
    for (let y = 0; y < 8; y++) for (let x = 0; x < 16; x++) {
      const alpha = item.alpha ? [0, 0.25, 0.5, 0.75, 1][(x + 2 * y) % 5] : 1;
      item.ctx.fillStyle = `rgba(${(29 + x * 17 + y * 3) % 256},${(71 + x * 7 + y * 13) % 256},${(131 + x * 11 + y * 5) % 256},${alpha})`;
      item.ctx.fillRect(x, y, 1, 1);
    }
    if (item.hdr) {
      try {
        if (typeof Float16Array !== "function") throw Error("Float16Array is unavailable");
        const pixels = new Float16Array(16 * 8 * 4);
        for (let index = 0; index < 128; index++) {
          pixels[index * 4] = index % 7 === 0 ? 2 : ((index * 17 + 29) % 256) / 255;
          pixels[index * 4 + 1] = index % 7 === 0 ? -0.25 : ((index * 7 + 71) % 256) / 255;
          pixels[index * 4 + 2] = ((index * 11 + 131) % 256) / 255;
          pixels[index * 4 + 3] = item.alpha ? [0, 0.25, 0.5, 0.75, 1][index % 5] : 1;
        }
        const input = new ImageData(pixels, 16, 8, { colorSpace: "display-p3", pixelFormat: "rgba-float16" });
        const before = [...new Uint8Array(pixels.buffer)];
        item.ctx.putImageData(input, 0, 0);
        item.hdrInput = { type: pixels.constructor.name, colorSpace: input.colorSpace, pixelFormat: input.pixelFormat,
          width: input.width, height: input.height, before, after: [...new Uint8Array(pixels.buffer)] };
      } catch (error) { item.hdrInput = { error: failure(error) }; }
    }
  };
  const reference = (item) => {
    const data = item.ctx.getImageData(0, 0, 16, 8, { colorSpace: item.hdr ? "display-p3" : "srgb" });
    const result = { kind: item.kind, alpha: item.alpha, requestedHdr: item.hdr, attributes: item.attributes,
      width: data.width, height: data.height, colorSpace: data.colorSpace, pixelFormat: data.pixelFormat,
      rgba: [...new Uint8Array(data.data.buffer, data.data.byteOffset, data.data.byteLength)] };
    if (item.hdr) {
      result.hdrInput = item.hdrInput;
      try {
        const half = item.ctx.getImageData(0, 0, 16, 8, { colorSpace: "display-p3", pixelFormat: "rgba-float16" });
        result.float16 = { width: half.width, height: half.height, colorSpace: half.colorSpace,
          pixelFormat: half.pixelFormat, type: half.data.constructor.name,
          bytes: [...new Uint8Array(half.data.buffer, half.data.byteOffset, half.data.byteLength)] };
      } catch (error) { result.float16 = { error: failure(error) }; }
    }
    return result;
  };
  const from = (source, init = {}) => new VideoFrame(source, { timestamp: 700, ...init });
  const itemCase = async (name, item, make) => {
    output.cases[name] = await run(async () => ({ reference: reference(item), frame: await inspect(await make(), item.hdr) }));
  };
  if (typeof VideoFrame !== "function") return { ...output, status: "not_exposed" };
  try {
    output.hdrDestinationCarrier = await run(halfCarrier);
    const kinds = typeof document === "object" ? ["html", "offscreen"] : ["offscreen"];
    for (const kind of kinds) for (const alpha of [false, true]) {
      if (kind === "offscreen" && typeof OffscreenCanvas !== "function") {
        output.cases[`${kind}:${alpha}`] = { status: "not_exposed" }; continue;
      }
      const item = canvas(kind, alpha); paint(item);
      const name = `${kind}:${alpha ? "alpha" : "opaque"}`;
      await itemCase(`${name}:direct`, item, () => from(item.value));
      await itemCase(`${name}:visibleCrop`, item, () => from(item.value,
        { visibleRect: { x: 4, y: 2, width: 8, height: 4 } }));
      await itemCase(`${name}:cloneFrame`, item, () => {
        const source = from(item.value); try { return source.clone(); } finally { source.close(); }
      });
      await itemCase(`${name}:structuredCloneFrame`, item, () => {
        const source = from(item.value); try { return structuredClone(source); } finally { source.close(); }
      });
      if (typeof createImageBitmap === "function") {
        for (const premultiplyAlpha of ["none", "default"])
          await itemCase(`${name}:bitmap:${premultiplyAlpha}`, item, async () => {
            const bitmap = await makeBitmap(item.value, { premultiplyAlpha });
            try { return from(bitmap); } finally { bitmap.close(); }
          });
        await itemCase(`${name}:croppedBitmap`, item, async () => {
          const bitmap = await makeBitmap(item.value, 4, 2, 8, 4, { premultiplyAlpha: "none" });
          try { return from(bitmap); } finally { bitmap.close(); }
        });
        await itemCase(`${name}:structuredCloneBitmap`, item, async () => {
          const bitmap = await makeBitmap(item.value, { premultiplyAlpha: "none" });
          let clone;
          try { clone = structuredClone(bitmap); return from(clone); }
          finally { clone?.close(); bitmap.close(); }
        });
      }
      if (kind === "offscreen") await itemCase(`${name}:transferBitmap`, item, () => {
        const bitmap = item.value.transferToImageBitmap();
        try { return from(bitmap); } finally { bitmap.close(); }
      });
    }
    if (typeof OffscreenCanvas === "function") {
      for (const alpha of [false, true]) {
        const item = canvas("offscreen", alpha, true); paint(item);
        const name = `hdr:${alpha ? "alpha" : "opaque"}`;
        await itemCase(`${name}:direct`, item, () => from(item.value));
        await itemCase(`${name}:visibleCrop`, item, () => from(item.value, { visibleRect: { x: 4, y: 2, width: 8, height: 4 } }));
        await itemCase(`${name}:cloneFrame`, item, () => {
          const source = from(item.value); try { return source.clone(); } finally { source.close(); }
        });
        await itemCase(`${name}:structuredCloneFrame`, item, () => {
          const source = from(item.value); try { return structuredClone(source); } finally { source.close(); }
        });
        await itemCase(`${name}:croppedBitmap`, item, async () => {
          const bitmap = await makeBitmap(item.value, 4, 2, 8, 4, { premultiplyAlpha: "none" });
          try { return from(bitmap); } finally { bitmap.close(); }
        });
        await itemCase(`${name}:bitmap`, item, async () => {
          const bitmap = await makeBitmap(item.value, { premultiplyAlpha: "none" });
          try { return from(bitmap); } finally { bitmap.close(); }
        });
        await itemCase(`${name}:transferBitmap`, item, () => {
          const bitmap = item.value.transferToImageBitmap();
          try { return from(bitmap); } finally { bitmap.close(); }
        });
      }
    }
    const data = new Uint8Array(8 * 4 * 4);
    for (let index = 0; index < data.length; index++) data[index] = (index * 37 + 19) & 255;
    output.cases.userBuffer = await run(async () => ({ original: [...data], frame: await inspect(new VideoFrame(data,
      { format: "RGBA", codedWidth: 8, codedHeight: 4, timestamp: 701, colorSpace: { primaries: "bt709", transfer: "iec61966-2-1", matrix: "rgb", fullRange: true } })) }));
    if (typeof ImageData === "function" && typeof createImageBitmap === "function")
      output.cases.imageDataBuffer = await run(async () => {
        const bitmap = await makeBitmap(new ImageData(new Uint8ClampedArray(data), 8, 4), { premultiplyAlpha: "none" });
        try { return { original: [...data], frame: await inspect(from(bitmap)) }; } finally { bitmap.close(); }
      });
    if (options.transferredBitmap)
      output.cases.inboundBitmap = await run(() => inspect(from(options.transferredBitmap)));
    if (options.transferredFrame)
      output.cases.inboundFrame = await run(() => inspect(options.transferredFrame));
    if (options.transferredHdrBitmap)
      output.cases.inboundHdrBitmap = await run(() => inspect(from(options.transferredHdrBitmap), true));
    if (options.transferredHdrFrame)
      output.cases.inboundHdrFrame = await run(() => inspect(options.transferredHdrFrame, true));
    if (options.transferredCanvas) {
      const item = canvas("transferredOffscreen", true, false, options.transferredCanvas); paint(item);
      await itemCase("inboundCanvas", item, () => from(item.value));
    }
    if (typeof document === "object" && typeof MediaStreamTrackProcessor === "function") {
      output.cases.captureStream = await run(async () => {
        const item = canvas("html", true); paint(item);
        const expected = reference(item); const stream = item.value.captureStream(0);
        const track = stream.getVideoTracks()[0]; let reader;
        try {
          reader = new MediaStreamTrackProcessor({ track }).readable.getReader();
          let accepting = true;
          const pending = reader.read();
          pending.then((item) => { if (!accepting) item.value?.close(); }, () => {});
          track.requestFrame(); paint(item);
          let first;
          try { first = await bounded(pending); } finally { accepting = false; }
          if (first.done || !first.value) throw Error("Canvas capture ended without pixels");
          return { reference: expected, frame: await inspect(first.value) };
        } finally {
          for (const live of stream.getTracks()) live.stop();
          if (reader) { try { await bounded(reader.cancel()); } finally { reader.releaseLock(); } }
        }
      });
    } else output.cases.captureStream = { status: "not_exposed" };
    if (!options.worker && typeof Worker === "function" && typeof OffscreenCanvas === "function") {
      output.worker = await run(async () => {
        let bitmap, frame, hdrBitmap, hdrFrame, worker, url;
        try {
          const item = canvas("offscreen", true); paint(item);
          bitmap = await makeBitmap(item.value, { premultiplyAlpha: "none" });
          frame = from(item.value); const offscreen = new OffscreenCanvas(16, 8);
          const hdr = canvas("offscreen", true, true); paint(hdr);
          hdrBitmap = await makeBitmap(hdr.value, { premultiplyAlpha: "none" });
          hdrFrame = from(hdr.value);
          output.workerInputs = reference(item); output.workerInputsHdr = reference(hdr);
          const script = `onmessage=async({data})=>{try{postMessage({ok:true,value:await (${accountCanvasTransferProbe.toString()})({worker:true,transferredBitmap:data.bitmap,transferredFrame:data.frame,transferredCanvas:data.canvas,transferredHdrBitmap:data.hdrBitmap,transferredHdrFrame:data.hdrFrame})})}catch(error){postMessage({ok:false,error:{name:String(error.name),message:String(error.message)}})}}`;
          url = URL.createObjectURL(new Blob([script], { type: "text/javascript" }));
          worker = new Worker(url);
          const response = new Promise((resolve, reject) => {
            worker.onmessage = ({ data: result }) => result.ok ? resolve(result.value) : reject(Error(JSON.stringify(result.error)));
            worker.onerror = (event) => reject(Error(String(event.message).slice(0, 160)));
          });
          worker.postMessage({ bitmap, frame, canvas: offscreen, hdrBitmap, hdrFrame }, [bitmap, frame, offscreen, hdrBitmap, hdrFrame]);
          output.transferredState = { bitmapWidth: bitmap.width, frameWidth: frame.codedWidth,
            hdrBitmapWidth: hdrBitmap.width, hdrFrameWidth: hdrFrame.codedWidth };
          return await bounded(response);
        } finally {
          worker?.terminate(); if (url) URL.revokeObjectURL(url);
          bitmap?.close(); frame?.close(); hdrBitmap?.close(); hdrFrame?.close();
        }
      });
    }
    if (options.taintUrl && typeof document === "object") {
      const url = new URL(options.taintUrl);
      if (url.protocol !== "https:" || !["example.com", "example.org"].includes(url.hostname) ||
          url.origin === location.origin || url.pathname !== "/cm-canvas-transfer-taint.png" || url.search || url.hash)
        throw Error("Taint fixture URL was not an allowed cross-origin test image");
      output.security = await run(async () => {
        const image = new Image();
        await bounded(new Promise((resolve, reject) => { image.onload = resolve; image.onerror = () => reject(Error("Taint fixture load failed")); image.src = url.href; }));
        const item = canvas("html", true); item.ctx.drawImage(image, 0, 0);
        const reads = await run(() => item.ctx.getImageData(0, 0, 1, 1));
        const frame = await run(() => inspect(from(item.value)));
        const capture = await run(() => {
          const stream = item.value.captureStream();
          try { return stream.getTracks().map((track) => track.kind); }
          finally { for (const track of stream.getTracks()) track.stop(); }
        });
        return { reads, frame, capture };
      });
    } else output.security = { status: "not_requested" };
    output.status = "executed";
  } catch (error) { output.status = "error"; output.error = failure(error); }
  finally { options.transferredBitmap?.close(); options.transferredFrame?.close();
    options.transferredHdrBitmap?.close(); options.transferredHdrFrame?.close(); }
  return output;
})
