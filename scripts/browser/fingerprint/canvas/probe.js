(async function accountCanvasReadbackProbe(options = {}) {
  const failure = (value) => ({ name: String(value?.name || "Error").slice(0, 80),
    message: String(value?.message || value).slice(0, 160) });
  const deadline = async (promise, label) => {
    let timer;
    try {
      return await Promise.race([promise, new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error(`${label} timeout`)), 5000);
      })]);
    } finally { clearTimeout(timer); }
  };
  const pixels = (image) => ({ width: image.width, height: image.height,
    arrayType: image.data.constructor.name,
    bytes: [...new Uint8Array(image.data.buffer, image.data.byteOffset, image.data.byteLength)] });
  const create = (kind, width, height) => {
    if (kind === "offscreen") return new OffscreenCanvas(width, height);
    const value = document.createElement("canvas");
    value.width = width;
    value.height = height;
    return value;
  };
  const draw = (context) => {
    context.clearRect(0, 0, 16, 4);
    for (let y = 0; y < 4; y++) {
      for (let x = 2; x < 16; x++) {
        context.fillStyle = `rgba(${40 + x * 9},${70 + y * 30},${190 - x * 6},${[0.25, 0.5, 0.75, 1][(x + y) % 4]})`;
        context.fillRect(x, y, 1, 1);
      }
    }
  };
  const output = { kind: "cm-canvas-readback-v2", cases: [] };
  const kinds = [];
  if (typeof document === "object") kinds.push("html");
  if (typeof OffscreenCanvas === "function") kinds.push("offscreen");
  for (const kind of kinds) {
    const result = { canvas: kind, executed: false, formats: {} };
    let bitmap;
    try {
      const canvas = create(kind, 16, 4);
      const context = canvas.getContext("2d", options.hdr === true
        ? { colorType: "float16", colorSpace: "display-p3" } : {});
      if (!context) throw Error("Canvas 2D unavailable");
      result.contextAttributes = context.getContextAttributes?.() || null;
      result.requestedHdr = options.hdr === true;
      const colorSpace = result.contextAttributes?.colorSpace || "srgb";
      result.colorSpace = colorSpace;
      draw(context);
      if (options.hdr === true && result.contextAttributes?.colorType === "float16" &&
          typeof Float16Array === "function") {
        const data = new Float16Array(8 * 4);
        for (let index = 0; index < 8; index++) data.set([1.5, -0.25, 0.375, 1], index * 4);
        const image = new ImageData(data, 8, 1, { colorSpace, pixelFormat: "rgba-float16" });
        context.putImageData(image, 8, 3);
        result.hdrInput = { x: 8, y: 3, width: 8, height: 1,
          expectedUnpremultiplied: [1.5, -0.25, 0.375, 1] };
      }
      for (const format of ["rgba-unorm8", "rgba-float16", "rgba-float32"]) {
        try {
          const settings = { pixelFormat: format, colorSpace };
          const first = context.getImageData(0, 0, 16, 4, settings);
          const expectedType = { "rgba-unorm8": "Uint8ClampedArray",
            "rgba-float16": "Float16Array", "rgba-float32": "Float32Array" }[format];
          result.formats[format] = {
            status: first.data.constructor.name === expectedType ? "executed" : "not_exposed",
            expectedType, first: pixels(first),
            repeated: pixels(context.getImageData(0, 0, 16, 4, settings)),
            crop: pixels(context.getImageData(3, 1, 8, 2, settings)),
          };
        } catch (error) {
          result.formats[format] = { status: ["TypeError", "NotSupportedError"].includes(error?.name)
            ? "unsupported" : "error", error: failure(error) };
        }
      }
      const blob = await deadline(kind === "offscreen" ? canvas.convertToBlob({ type: "image/png" })
        : new Promise((resolve, reject) => canvas.toBlob((value) => value ? resolve(value)
          : reject(Error("Canvas toBlob returned null")), "image/png")), "PNG encoding");
      if (blob.size > 16384) throw Error("Owned PNG fixture exceeded bound");
      result.png = { type: blob.type, bytes: [...new Uint8Array(await blob.arrayBuffer())] };
      if (kind === "html") {
        const url = canvas.toDataURL("image/png");
        if (!url.startsWith("data:image/png;base64,") || url.length > 32768) {
          throw Error("Owned data URL has an unexpected type or length");
        }
        result.dataURL = { bytes: [...Uint8Array.from(atob(url.split(",")[1]), (value) => value.charCodeAt(0))] };
      }
      if (typeof createImageBitmap === "function") {
        bitmap = await deadline(createImageBitmap(blob), "PNG decoding");
        const decoded = create(kind, 16, 4).getContext("2d", { willReadFrequently: true,
          colorSpace, ...(options.hdr === true ? { colorType: "float16" } : {}) });
        if (!decoded) throw Error("PNG readback context unavailable");
        decoded.drawImage(bitmap, 0, 0);
        result.decodedContextAttributes = decoded.getContextAttributes?.() || null;
        result.decodedPNG = pixels(decoded.getImageData(0, 0, 16, 4,
          { colorSpace, pixelFormat: "rgba-unorm8" }));
        if (options.hdr === true && result.hdrInput) {
          result.decodedHdrCrop = pixels(decoded.getImageData(8, 3, 8, 1,
            { colorSpace, pixelFormat: "rgba-float16" }));
        }
      } else {
        result.decodedPNG = { status: "unsupported" };
      }
      result.executed = true;
    } catch (error) {
      result.error = failure(error);
    } finally {
      bitmap?.close();
    }
    output.cases.push(result);
  }
  return output;
})
