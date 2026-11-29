globalThis.cmAccountDeviceProbe = async function () {
  const digest = async (bytes) => {
    const result = await crypto.subtle.digest("SHA-256", bytes);
    return [...new Uint8Array(result)].map((v) => v.toString(16).padStart(2, "0")).join("");
  };
  const equal = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);
  const canvas = () => new OffscreenCanvas(16, 8);
  const gpu = (version) => {
    const gl = canvas().getContext(version, { antialias: false, preserveDrawingBuffer: true });
    if (!gl) return { supported: false };
    const info = gl.getExtension("WEBGL_debug_renderer_info");
    gl.clearColor(0.26, 0.48, 0.76, 0.5);
    gl.clear(gl.COLOR_BUFFER_BIT);
    const pixels = new Uint8Array(16 * 8 * 4);
    gl.readPixels(0, 0, 16, 8, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    if (gl.getError() !== gl.NO_ERROR) throw Error("GPU readback failed");
    const params = {};
    for (const name of ["MAX_TEXTURE_SIZE", "MAX_CUBE_MAP_TEXTURE_SIZE",
      "MAX_RENDERBUFFER_SIZE", "MAX_VERTEX_ATTRIBS", "MAX_TEXTURE_IMAGE_UNITS",
      "MAX_VERTEX_TEXTURE_IMAGE_UNITS", "MAX_COMBINED_TEXTURE_IMAGE_UNITS",
      ...(version === "webgl2" ? ["MAX_3D_TEXTURE_SIZE", "MAX_ARRAY_TEXTURE_LAYERS"] : [])]) {
      params[name] = gl.getParameter(gl[name]);
    }
    return { supported: true, gl, pixels, params,
      vendor: info ? gl.getParameter(info.UNMASKED_VENDOR_WEBGL) : null,
      renderer: info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : null };
  };
  const first = gpu("webgl");
  const second = gpu("webgl2");
  const result = {
    hardwareConcurrency: navigator.hardwareConcurrency,
    deviceMemory: navigator.deviceMemory ?? null,
    language: navigator.language,
    languages: [...navigator.languages],
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  };
  const extraReadbacks = async (gl) => {
    const pairs = [
      ["rgb565", gl.RGB565, gl.RGB, gl.UNSIGNED_SHORT_5_6_5, Uint16Array, [0x6418, 0x6418, 0x6418, 0x6418]],
      ["rgba4", gl.RGBA4, gl.RGBA, gl.UNSIGNED_SHORT_4_4_4_4, Uint16Array, [0x47b8, 0x47b8, 0x47b8, 0x47b8]],
      ["rgb5a1", gl.RGB5_A1, gl.RGBA, gl.UNSIGNED_SHORT_5_5_5_1, Uint16Array, [0x3bbf, 0x3bbf, 0x3bbf, 0x3bbf]],
      ["rgb10a2", gl.RGB10_A2, gl.RGBA, gl.UNSIGNED_INT_2_10_10_10_REV, Uint32Array,
        [0xa0080200, 0xa0080200, 0xa0080200, 0xa0080200]],
    ];
    if (gl.getExtension("EXT_color_buffer_float")) {
      pairs.push(["rgba16f", gl.RGBA16F, gl.RGBA, gl.HALF_FLOAT, Uint16Array,
        [0x3400, 0x3800, 0x3a00, 0x3800, 0x3400, 0x3800, 0x3a00, 0x3800,
          0x3400, 0x3800, 0x3a00, 0x3800, 0x3400, 0x3800, 0x3a00, 0x3800]]);
      pairs.push(["r11g11b10f", gl.R11F_G11F_B10F, gl.RGB,
        gl.UNSIGNED_INT_10F_11F_11F_REV, Uint32Array,
        [0x741c0340, 0x741c0340, 0x741c0340, 0x741c0340]]);
    }
    const norm16 = gl.getExtension("EXT_texture_norm16");
    if (norm16) {
      pairs.push(["rgba16", norm16.RGBA16_EXT, gl.RGBA, gl.UNSIGNED_SHORT, Uint16Array,
        [16384, 32768, 49152, 32768, 16384, 32768, 49152, 32768,
          16384, 32768, 49152, 32768, 16384, 32768, 49152, 32768]]);
    }
    const observations = [];
    for (const [name, internal, format, type, ArrayType, input] of pairs) {
      const texture = gl.createTexture(), framebuffer = gl.createFramebuffer();
      let buffer = null;
      const sharedStandard = ["rgb565", "rgba4", "rgb5a1", "r11g11b10f"].includes(name);
      const upload = new ArrayType(input);
      try {
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texImage2D(gl.TEXTURE_2D, 0, internal, 2, 2, 0, format, type, upload);
        const uploadError = gl.getError();
        gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
        const status = gl.checkFramebufferStatus(gl.FRAMEBUFFER);
        if (uploadError !== gl.NO_ERROR || status !== gl.FRAMEBUFFER_COMPLETE) {
          observations.push({ name, executed: false, reason: "native_framebuffer_unavailable", uploadError, status,
            raw: { upload: [...new Uint8Array(upload.buffer)] } });
          continue;
        }
        const preferredFormat = gl.getParameter(gl.IMPLEMENTATION_COLOR_READ_FORMAT);
        const preferredType = gl.getParameter(gl.IMPLEMENTATION_COLOR_READ_TYPE);
        const pixelBytes = input.length * ArrayType.BYTES_PER_ELEMENT / 4;
        const rowBytes = Math.ceil(5 * pixelBytes / 8) * 8;
        const skipped = rowBytes + pixelBytes;
        const size = 16 + skipped + rowBytes + 2 * pixelBytes + 16;
        if (size > 256 || upload.byteLength > 64) throw Error("Owned GPU byte bound changed");
        const typedBytes = new Uint8Array(size).fill(0xa5);
        gl.pixelStorei(gl.PACK_ALIGNMENT, 8);
        gl.pixelStorei(gl.PACK_ROW_LENGTH, 5);
        gl.pixelStorei(gl.PACK_SKIP_PIXELS, 1);
        gl.pixelStorei(gl.PACK_SKIP_ROWS, 1);
        gl.readPixels(0, 0, 2, 2, format, type, new ArrayType(typedBytes.buffer), 16 / ArrayType.BYTES_PER_ELEMENT);
        const readError = gl.getError();
        if (readError !== gl.NO_ERROR) {
          if (preferredFormat === format && preferredType === type) throw Error("Advertised GPU read pair failed");
          if (!typedBytes.every((v) => v === 0xa5)) throw Error("Rejected GPU read changed its destination");
          observations.push({ name, executed: false, reason: "native_read_pair_unavailable",
            preferredFormat, preferredType, readError, destination_preserved: true,
            raw: { upload: [...new Uint8Array(upload.buffer)], typed: [...typedBytes] } });
          continue;
        }
        buffer = gl.createBuffer();
        gl.bindBuffer(gl.PIXEL_PACK_BUFFER, buffer);
        gl.bufferData(gl.PIXEL_PACK_BUFFER, new Uint8Array(size).fill(0xa5), gl.DYNAMIC_READ);
        gl.readPixels(0, 0, 2, 2, format, type, 16);
        if (gl.getError() !== gl.NO_ERROR) throw Error("Additional GPU PBO read failed");
        const actual = new Uint8Array(size);
        gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, actual);
        if (gl.getError() !== gl.NO_ERROR) throw Error("Additional GPU PBO extraction failed");
        const writes = (index) => [0, 1].some((row) => {
          const start = 16 + skipped + row * rowBytes;
          return index >= start && index < start + 2 * pixelBytes;
        });
        const beforeInvalid = actual.slice();
        gl.readPixels(0, 0, 2, 2, format, type, 17);
        const invalidOffsetError = gl.getError();
        const afterInvalid = new Uint8Array(size);
        gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, afterInvalid);
        const afterInvalidError = gl.getError();
        const source = new Uint8Array(upload.buffer);
        const exactValues = [0, 1].every((row) => [0, 1].every((column) =>
          [...Array(pixelBytes).keys()].every((byte) => actual[
            16 + skipped + row * rowBytes + column * pixelBytes + byte] ===
              source[(row * 2 + column) * pixelBytes + byte])));
        observations.push({ name, executed: true, preferredFormat, preferredType,
          shared_standard: sharedStandard, exact_values: exactValues,
          raw: { upload: [...source], typed: [...typedBytes], pbo: [...actual], afterInvalid: [...afterInvalid] },
          typed_matches_pbo: equal(typedBytes, actual),
          canaries_preserved: [...actual].every((v, i) => writes(i) || v === 0xa5),
          invalid_offset_error: invalidOffsetError === gl.INVALID_OPERATION,
          invalid_offset_code: invalidOffsetError, after_invalid_error: afterInvalidError,
          invalid_offset_preserved: equal(beforeInvalid, afterInvalid),
          binding_preserved: gl.getParameter(gl.PIXEL_PACK_BUFFER_BINDING) === buffer,
          pack_state: { alignment: gl.getParameter(gl.PACK_ALIGNMENT), rowLength: gl.getParameter(gl.PACK_ROW_LENGTH),
            skipPixels: gl.getParameter(gl.PACK_SKIP_PIXELS), skipRows: gl.getParameter(gl.PACK_SKIP_ROWS) },
          pack_state_preserved: gl.getParameter(gl.PACK_ROW_LENGTH) === 5 &&
            gl.getParameter(gl.PACK_SKIP_PIXELS) === 1 && gl.getParameter(gl.PACK_SKIP_ROWS) === 1 &&
            gl.getParameter(gl.PACK_ALIGNMENT) === 8,
          pixels: await digest(actual) });
      } finally {
        gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
        if (buffer) gl.deleteBuffer(buffer);
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        gl.deleteFramebuffer(framebuffer);
        gl.bindTexture(gl.TEXTURE_2D, null);
        gl.deleteTexture(texture);
        gl.pixelStorei(gl.PACK_ALIGNMENT, 4);
        gl.pixelStorei(gl.PACK_ROW_LENGTH, 0);
        gl.pixelStorei(gl.PACK_SKIP_PIXELS, 0);
        gl.pixelStorei(gl.PACK_SKIP_ROWS, 0);
        const cleanupErrors = [];
        for (let count = 0; count < 8; count++) {
          const error = gl.getError();
          if (error === gl.NO_ERROR) break;
          cleanupErrors.push(error);
        }
        if (cleanupErrors.length && observations.at(-1)?.name === name) {
          observations.at(-1).cleanup_errors = cleanupErrors;
        }
        if (cleanupErrors.length === 8) throw Error("GPU error queue did not settle");
      }
    }
    return observations;
  };
  for (const [name, value] of [["webgl", first], ["webgl2", second]]) {
    result[name] = value.supported ? {
      supported: true, pixels: await digest(value.pixels),
      params: value.params, vendor: value.vendor, renderer: value.renderer,
    } : { supported: false };
  }
  if (second.supported) {
    const gl = second.gl;
    const buffer = gl.createBuffer();
    const length = 176;
    const expected = new Uint8Array(length).fill(0xa5);
    gl.pixelStorei(gl.PACK_ALIGNMENT, 8);
    gl.pixelStorei(gl.PACK_ROW_LENGTH, 9);
    gl.pixelStorei(gl.PACK_SKIP_PIXELS, 2);
    gl.pixelStorei(gl.PACK_SKIP_ROWS, 1);
    gl.readPixels(3, 2, 4, 3, gl.RGBA, gl.UNSIGNED_BYTE, expected, 16);
    if (gl.getError() !== gl.NO_ERROR) throw Error("GPU typed pack failed");
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, buffer);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, new Uint8Array(length).fill(0xa5), gl.DYNAMIC_READ);
    gl.readPixels(3, 2, 4, 3, gl.RGBA, gl.UNSIGNED_BYTE, 16);
    if (gl.getError() !== gl.NO_ERROR) throw Error("GPU PBO pack failed");
    const actual = new Uint8Array(length);
    gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, actual);
    if (gl.getError() !== gl.NO_ERROR) throw Error("GPU PBO extraction failed");
    const written = (index) => [0, 1, 2].some((row) => {
      const start = 16 + 48 + row * 40;
      return index >= start && index < start + 16;
    });
    const canaries = [...actual].every((value, index) => written(index) || value === 0xa5);
    result.pbo = { typed_matches_pbo: equal(expected, actual), canaries_preserved: canaries,
      binding_preserved: gl.getParameter(gl.PIXEL_PACK_BUFFER_BINDING) === buffer,
      pack_state_preserved: gl.getParameter(gl.PACK_ALIGNMENT) === 8 &&
        gl.getParameter(gl.PACK_ROW_LENGTH) === 9 &&
        gl.getParameter(gl.PACK_SKIP_PIXELS) === 2 && gl.getParameter(gl.PACK_SKIP_ROWS) === 1,
      pixels: await digest(actual) };
    const untouched = new Uint8Array(length).fill(0x5a);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, untouched, gl.DYNAMIC_READ);
    gl.pixelStorei(gl.PACK_ROW_LENGTH, 1);
    gl.readPixels(0, 0, 4, 2, gl.RGBA, gl.UNSIGNED_BYTE, 0);
    result.pbo.invalid_pack_error = gl.getError() === gl.INVALID_OPERATION;
    const invalid = new Uint8Array(length);
    gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, invalid);
    result.pbo.invalid_pack_preserved = equal(invalid, untouched);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    gl.pixelStorei(gl.PACK_ALIGNMENT, 4);
    gl.pixelStorei(gl.PACK_ROW_LENGTH, 0);
    gl.pixelStorei(gl.PACK_SKIP_PIXELS, 0);
    gl.pixelStorei(gl.PACK_SKIP_ROWS, 0);
    const invalidTyped = new Uint8Array(16).fill(0x5a);
    gl.readPixels(0, 0, -1, 1, gl.RGBA, gl.UNSIGNED_BYTE, invalidTyped);
    result.pbo.invalid_typed_error = gl.getError() === gl.INVALID_VALUE;
    result.pbo.invalid_typed_preserved = invalidTyped.every((v) => v === 0x5a);
    gl.deleteBuffer(buffer);

    if (gl.getExtension("EXT_color_buffer_float")) {
      const texture = gl.createTexture();
      const framebuffer = gl.createFramebuffer();
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, 2, 2, 0, gl.RGBA, gl.FLOAT, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
      if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
        throw Error("GPU float framebuffer incomplete");
      }
      gl.clearColor(0.25, 0.5, 0.75, 0.5);
      gl.clear(gl.COLOR_BUFFER_BIT);
      const expectedFloat = new Float32Array(16);
      gl.readPixels(0, 0, 2, 2, gl.RGBA, gl.FLOAT, expectedFloat);
      if (gl.getError() !== gl.NO_ERROR) throw Error("GPU float typed read failed");
      const floatBuffer = gl.createBuffer();
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, floatBuffer);
      gl.bufferData(gl.PIXEL_PACK_BUFFER, new Uint8Array(96).fill(0xa5), gl.DYNAMIC_READ);
      gl.readPixels(0, 0, 2, 2, gl.RGBA, gl.FLOAT, 16);
      if (gl.getError() !== gl.NO_ERROR) throw Error("GPU float PBO read failed");
      const actualFloat = new Float32Array(16);
      gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 16, actualFloat);
      const allFloat = new Uint8Array(96);
      gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, allFloat);
      const beforeInvalid = allFloat.slice();
      gl.readPixels(0, 0, 2, 2, gl.RGBA, gl.FLOAT, 1);
      const unalignedError = gl.getError() === gl.INVALID_OPERATION;
      const afterInvalid = new Uint8Array(96);
      gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, afterInvalid);
      result.floatPbo = { supported: true,
        typed_matches_pbo: equal(new Uint8Array(expectedFloat.buffer), new Uint8Array(actualFloat.buffer)),
        alpha_preserved: [...actualFloat].every((v, i) => i % 4 !== 3 || v === 0.5),
        canaries_preserved: [...allFloat].every((v, i) => (i >= 16 && i < 80) || v === 0xa5),
        unaligned_error: unalignedError, unaligned_preserved: equal(beforeInvalid, afterInvalid),
        pixels: await digest(new Uint8Array(actualFloat.buffer)) };
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.deleteBuffer(floatBuffer);
      gl.deleteFramebuffer(framebuffer);
      gl.deleteTexture(texture);
    } else {
      result.floatPbo = { supported: false };
    }
    result.additionalReadbacks = await extraReadbacks(gl);
    result.readbackExtensions = { color_buffer_float: gl.getExtension("EXT_color_buffer_float") !== null,
      texture_norm16: gl.getExtension("EXT_texture_norm16") !== null };
    const integerTexture = gl.createTexture(), integerFramebuffer = gl.createFramebuffer();
    gl.bindTexture(gl.TEXTURE_2D, integerTexture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8UI, 1, 1, 0, gl.RGBA_INTEGER, gl.UNSIGNED_BYTE,
      new Uint8Array([17, 42, 63, 255]));
    gl.bindFramebuffer(gl.FRAMEBUFFER, integerFramebuffer);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, integerTexture, 0);
    const integerPixels = new Uint8Array(4);
    gl.readPixels(0, 0, 1, 1, gl.RGBA_INTEGER, gl.UNSIGNED_BYTE, integerPixels);
    const integerError = gl.getError();
    result.integerReadback = { exact: equal(integerPixels, [17, 42, 63, 255]),
      values: [...integerPixels], error: integerError, no_error: integerError === gl.NO_ERROR };
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.deleteFramebuffer(integerFramebuffer);
    gl.deleteTexture(integerTexture);
    const textureLimit = gl.getParameter(gl.MAX_TEXTURE_SIZE);
    const tooLargeTexture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tooLargeTexture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, textureLimit + 1, 1, 0,
      gl.RGBA, gl.UNSIGNED_BYTE, null);
    const textureError = gl.getError();
    result.textureLimitValidation = { rejected: textureError === gl.INVALID_VALUE,
      maximum: textureLimit, attempted: textureLimit + 1, error: textureError };
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.deleteTexture(tooLargeTexture);
  }
  if (navigator.gpu) {
    const limitNames = ["maxTextureDimension1D", "maxTextureDimension2D", "maxTextureDimension3D",
      "maxTextureArrayLayers", "maxBindGroups", "maxBindGroupsPlusVertexBuffers", "maxBindingsPerBindGroup",
      "maxDynamicUniformBuffersPerPipelineLayout", "maxDynamicStorageBuffersPerPipelineLayout",
      "maxSampledTexturesPerShaderStage", "maxSamplersPerShaderStage", "maxStorageBuffersPerShaderStage",
      "maxStorageTexturesPerShaderStage", "maxUniformBuffersPerShaderStage", "maxUniformBufferBindingSize",
      "maxStorageBufferBindingSize", "minUniformBufferOffsetAlignment", "minStorageBufferOffsetAlignment",
      "maxVertexBuffers", "maxBufferSize", "maxVertexAttributes", "maxVertexBufferArrayStride",
      "maxInterStageShaderVariables", "maxColorAttachments", "maxColorAttachmentBytesPerSample",
      "maxComputeWorkgroupStorageSize", "maxComputeInvocationsPerWorkgroup", "maxComputeWorkgroupSizeX",
      "maxComputeWorkgroupSizeY", "maxComputeWorkgroupSizeZ", "maxComputeWorkgroupsPerDimension",
      "maxStorageBuffersInFragmentStage", "maxStorageTexturesInFragmentStage",
      "maxStorageBuffersInVertexStage", "maxStorageTexturesInVertexStage", "maxImmediateSize"];
    const adapter = await navigator.gpu.requestAdapter();
    result.webgpu = adapter ? {
      supported: true, vendor: adapter.info.vendor, architecture: adapter.info.architecture,
      device: adapter.info.device, description: adapter.info.description,
      isFallbackAdapter: adapter.info.isFallbackAdapter,
      subgroupMinSize: adapter.info.subgroupMinSize, subgroupMaxSize: adapter.info.subgroupMaxSize,
      developer_info: Object.fromEntries(["driver", "backend", "type", "powerPreference", "d3dShaderModel",
        "vkDriverVersion", "memoryHeaps", "subgroupMatrixConfigs"].map((key) => [key, adapter.info[key] ?? null])),
      features: [...adapter.features].sort(),
      limits: Object.fromEntries(limitNames.map((key) => [key, adapter.limits[key]])),
    } : { supported: false };
    if (adapter) {
      const probeAdapter = await navigator.gpu.requestAdapter();
      if (!probeAdapter) throw Error("GPU validation adapter became unavailable");
      let excessDevice = null, rejected = false, requiredError = null;
      try {
        excessDevice = await probeAdapter.requestDevice({ requiredLimits: {
          maxTextureDimension2D: probeAdapter.limits.maxTextureDimension2D + 1 } });
      } catch (error) {
        requiredError = error.name;
        rejected = error.name === "OperationError";
      } finally {
        excessDevice?.destroy();
      }
      result.webgpu.required_limit_rejected = rejected;
      result.webgpu.required_limit_request = { name: "maxTextureDimension2D",
        available: probeAdapter.limits.maxTextureDimension2D,
        requested: probeAdapter.limits.maxTextureDimension2D + 1, error: requiredError };
      result.webgpu.hidden_feature_rejections = [];
      for (const name of ["chromium-experimental-sampling-resource-table",
        "chromium-experimental-timestamp-query-inside-passes", "chromium-experimental-multi-draw-indirect",
        "chromium-experimental-subgroup-matrix", "texture-compression-unaligned"]) {
        const candidate = await navigator.gpu.requestAdapter();
        if (!candidate) throw Error("GPU feature adapter became unavailable");
        let unexpected = null, failure = null;
        try { unexpected = await candidate.requestDevice({ requiredFeatures: [name] }); }
        catch (error) { failure = error.name; }
        finally { unexpected?.destroy(); }
        result.webgpu.hidden_feature_rejections.push({ name, error: failure });
      }
      const requestedFeatures = adapter.features.has("shader-f16") ? ["shader-f16"] : [];
      const device = await adapter.requestDevice({ requiredFeatures: requestedFeatures });
      const buffers = [];
      try {
        result.webgpu.device_limits = Object.fromEntries(Object.keys(result.webgpu.limits)
          .map((name) => [name, device.limits[name]]));
        result.webgpu.requested_features = requestedFeatures;
        result.webgpu.device_features = [...device.features].sort();
        device.pushErrorScope("validation");
        const excessBuffer = device.createBuffer({ size: device.limits.maxBufferSize + 4,
          usage: GPUBufferUsage.COPY_DST });
        const validation = await device.popErrorScope();
        excessBuffer.destroy();
        result.webgpu.actual_limit_enforced = validation !== null;
        result.webgpu.limit_validation = { requested: device.limits.maxBufferSize + 4,
          available: device.limits.maxBufferSize, error: validation?.constructor.name ?? null };
        const useF16 = requestedFeatures.includes("shader-f16");
        result.webgpu.compute_mode = useF16 ? "shader-f16" : "u32";
        const shader = device.createShaderModule({ code: `
          ${useF16 ? "enable f16;" : ""}
          @group(0) @binding(0) var<storage, read_write> result: array<u32>;
          @compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3u) {
            if (id.x < 4u) { result[id.x] = ${useF16 ? "u32(f16(id.x) * f16(3.0) + f16(7.0))" : "id.x * 3u + 7u"}; }
          }` });
        const pipeline = await device.createComputePipelineAsync({ layout: "auto",
          compute: { module: shader, entryPoint: "main" } });
        const output = device.createBuffer({ size: 16, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC });
        const readback = device.createBuffer({ size: 16, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
        buffers.push(output, readback);
        const group = device.createBindGroup({ layout: pipeline.getBindGroupLayout(0),
          entries: [{ binding: 0, resource: { buffer: output } }] });
        const encoder = device.createCommandEncoder();
        const pass = encoder.beginComputePass();
        pass.setPipeline(pipeline); pass.setBindGroup(0, group); pass.dispatchWorkgroups(4); pass.end();
        encoder.copyBufferToBuffer(output, 0, readback, 0, 16);
        device.queue.submit([encoder.finish()]);
        await readback.mapAsync(GPUMapMode.READ);
        result.webgpu.compute_values = [...new Uint32Array(readback.getMappedRange())];
        result.webgpu.compute_exact = equal(result.webgpu.compute_values, [7, 10, 13, 16]);
        readback.unmap();
      } finally {
        for (const buffer of buffers) buffer.destroy();
        device.destroy();
      }
    }
  } else {
    result.webgpu = { supported: false };
  }
  if (typeof screen !== "undefined") {
    result.screen = { width: screen.width, height: screen.height,
      availWidth: screen.availWidth, availHeight: screen.availHeight,
      colorDepth: screen.colorDepth, pixelDepth: screen.pixelDepth,
      devicePixelRatio, innerWidth, innerHeight, outerWidth, outerHeight,
      css_width_matches: matchMedia(`(device-width: ${screen.width}px)`).matches,
      css_height_matches: matchMedia(`(device-height: ${screen.height}px)`).matches,
      css_dpr_matches: matchMedia(`(resolution: ${devicePixelRatio}dppx)`).matches };
  }
  return result;
};
