/* Native diagnostics only. Baseline provenance is verified outside the page. */
globalThis.cmAccountScreenReadBaseline = function (value) {
  const allowed = ['kind', 'screen', 'deviceScaleFactor', 'pageZoom', 'contentBounds',
    'outerBounds', 'viewportCss', 'media'];
  if (!value || Array.isArray(value) || value.kind !== 'cm-native-screen-baseline-v1' ||
      Object.keys(value).some(key => !allowed.includes(key))) {
    throw new Error('An explicit native driver baseline is required');
  }
  const number = (v, positive = false) => typeof v === 'number' && Number.isFinite(v) &&
    Math.abs(v) <= 2 ** 30 && (!positive || v > 0);
  const fields = ['width', 'height', 'availWidth', 'availHeight', 'availLeft', 'availTop'];
  const screenKeys = [...fields, 'colorDepth', 'pixelDepth', 'isExtended'];
  if (!value.screen || Array.isArray(value.screen) ||
      Object.keys(value.screen).some(key => !screenKeys.includes(key)) ||
      !fields.every(key => Number.isInteger(value.screen[key]) &&
        number(value.screen[key], !key.endsWith('Left') && !key.endsWith('Top'))) ||
      !number(value.deviceScaleFactor, true) ||
      value.deviceScaleFactor > 64 || !number(value.pageZoom, true) || value.pageZoom > 16) {
    throw new Error('Invalid native display baseline');
  }
  if (Math.max(...fields.slice(0, 4).map(key => value.screen[key])) > 131072 ||
      value.screen.availWidth > value.screen.width || value.screen.availHeight > value.screen.height) {
    throw new Error('Invalid native work area');
  }
  const box = bounds => bounds && ['x', 'y', 'width', 'height'].every(key =>
    number(bounds[key], key === 'width' || key === 'height')) &&
    Object.keys(bounds).length === 4;
  if (value.contentBounds !== undefined && !box(value.contentBounds)) {
    throw new Error('Invalid native content bounds');
  }
  if (value.outerBounds !== undefined && !box(value.outerBounds)) {
    throw new Error('Invalid native outer bounds');
  }
  for (const key of ['colorDepth', 'pixelDepth']) {
    if (value.screen[key] !== undefined && (!Number.isInteger(value.screen[key]) ||
        value.screen[key] <= 0 || value.screen[key] > 128)) throw new Error('Invalid color depth');
  }
  if (value.screen.isExtended !== undefined && typeof value.screen.isExtended !== 'boolean') {
    throw new Error('Invalid display topology flag');
  }
  if (value.viewportCss !== undefined && (!value.viewportCss ||
      Object.keys(value.viewportCss).length !== 2 ||
      !['width', 'height'].every(key => number(value.viewportCss[key], true)))) {
    throw new Error('Invalid native frame CSS viewport');
  }
  if (value.media !== undefined && (!value.media || Array.isArray(value.media) ||
      Object.keys(value.media).some(key => !['deviceWidth', 'deviceHeight', 'resolution',
        'resolutionLower', 'resolutionUpper', 'width', 'height', 'widthLower', 'widthUpper',
        'heightLower', 'heightUpper', 'landscape', 'fullscreen', 'gamutSrgb', 'gamutP3',
        'gamutRec2020', 'hdr', 'color8'].includes(key)) ||
      !Object.values(value.media).every(item => typeof item === 'boolean'))) {
    throw new Error('Invalid native media baseline');
  }
  return value;
};

globalThis.cmAccountScreenProbe = async function (options = {}) {
  if (typeof window === 'undefined' || typeof screen === 'undefined') {
    return {kind: 'cm-screen-native-v2', supported: false};
  }
  const pick = (object, keys) => Object.fromEntries(keys.map(key => [key, object[key]]));
  const screenFields = ['width', 'height', 'availWidth', 'availHeight', 'availLeft',
    'availTop', 'colorDepth', 'pixelDepth', 'isExtended'];
  const windowFields = ['innerWidth', 'innerHeight', 'outerWidth', 'outerHeight',
    'screenX', 'screenY', 'screenLeft', 'screenTop', 'devicePixelRatio'];
  const media = query => matchMedia(query).matches;
  const baseline = options.nativeBaseline === undefined ? null :
    cmAccountScreenReadBaseline(options.nativeBaseline);
  const result = {
    kind: 'cm-screen-native-v2', supported: true, topLevel: window === top,
    screen: pick(screen, screenFields), window: pick(window, windowFields),
    orientation: screen.orientation ? pick(screen.orientation, ['type', 'angle']) : null,
    visualViewport: globalThis.visualViewport ? pick(visualViewport,
      ['width', 'height', 'scale', 'offsetLeft', 'offsetTop']) : null,
    media: {
      deviceWidth: media(`(device-width: ${screen.width}px)`),
      deviceHeight: media(`(device-height: ${screen.height}px)`),
      resolution: media(`(resolution: ${devicePixelRatio}dppx)`),
      resolutionLower: media(`(min-resolution: ${devicePixelRatio - 0.00001}dppx)`),
      resolutionUpper: media(`(max-resolution: ${devicePixelRatio + 0.00001}dppx)`),
      width: media(`(width: ${innerWidth}px)`),
      height: media(`(height: ${innerHeight}px)`),
      widthLower: media(`(min-width: ${Math.max(0, innerWidth - 1)}px)`),
      widthUpper: media(`(max-width: ${innerWidth + 1}px)`),
      heightLower: media(`(min-height: ${Math.max(0, innerHeight - 1)}px)`),
      heightUpper: media(`(max-height: ${innerHeight + 1}px)`),
      landscape: media('(orientation: landscape)'),
      fullscreen: media('(display-mode: fullscreen)'),
      gamutSrgb: media('(color-gamut: srgb)'),
      gamutP3: media('(color-gamut: p3)'),
      gamutRec2020: media('(color-gamut: rec2020)'),
      hdr: media('(dynamic-range: high)'),
      color8: media('(color: 8)')
    }, screenDetails: {supported: typeof getScreenDetails === 'function', state: 'not-requested'},
    canvas: {executed: false, reason: 'document_body_unavailable'}
  };
  if (document.body) {
    const measure = document.createElement('div');
    measure.style.cssText = 'position:fixed;left:0;top:0;width:100vw;height:100vh;visibility:hidden;pointer-events:none;';
    document.body.append(measure);
    const box = measure.getBoundingClientRect();
    result.cssViewport = {width: box.width, height: box.height};
    measure.remove();
    const canvas = document.createElement('canvas');
    canvas.style.cssText = 'position:fixed;left:0;top:0;width:96px;height:48px;visibility:hidden;pointer-events:none;border:0;padding:0;writing-mode:horizontal-tb;';
    document.body.append(canvas);
    let observer, timer;
    try {
      const pixels = await new Promise(resolve => {
        if (typeof ResizeObserver !== 'function') {resolve(null); return;}
        observer = new ResizeObserver(entries => {
          const entry = entries.find(item => item.target === canvas);
          const size = entry?.devicePixelContentBoxSize?.[0];
          if (size) resolve({width: size.inlineSize, height: size.blockSize});
        });
        timer = setTimeout(() => resolve(null), 1000);
        try {observer.observe(canvas, {box: 'device-pixel-content-box'});}
        catch {resolve(null);}
      });
      const rect = canvas.getBoundingClientRect();
      result.canvas = {executed: true, css: {width: rect.width, height: rect.height},
        devicePixelContentBox: pixels, backing: null, pixelRead: null};
      if (pixels && ['width', 'height'].every(key => Number.isInteger(pixels[key]) &&
          pixels[key] > 0 && pixels[key] <= 4096)) {
        canvas.width = pixels.width;
        canvas.height = pixels.height;
        const context = canvas.getContext('2d');
        if (context) {
          context.fillStyle = '#234669';
          context.fillRect(0, 0, canvas.width, canvas.height);
          const image = context.getImageData(0, 0, canvas.width, canvas.height);
          result.canvas.backing = {width: canvas.width, height: canvas.height};
          result.canvas.pixelRead = {width: image.width, height: image.height,
            byteLength: image.data.byteLength};
        }
      }
    } catch (error) {
      result.canvas.error = error.name;
    } finally {
      clearTimeout(timer);
      observer?.disconnect();
      canvas.remove();
    }
  }
  if (result.screenDetails.supported) {
    let permission = 'unknown';
    try {
      permission = (await navigator.permissions.query({name: 'window-management'})).state;
    } catch (error) {
      permission = error.name;
    }
    result.screenDetails.permission = permission;
    if (permission === 'granted' || options.requestScreenDetails === true) {
      try {
        const details = await getScreenDetails();
        const fields = [...screenFields, 'left', 'top', 'isPrimary', 'isInternal',
          'devicePixelRatio', 'label', 'hdrHeadroom', 'highDynamicRangeHeadroom'];
        result.screenDetails.state = 'read';
        result.screenDetails.currentScreen = pick(details.currentScreen, fields);
        result.screenDetails.screens = Array.from(details.screens, item => pick(item, fields));
      } catch (error) {
        result.screenDetails.state = error.name;
      }
    }
  }
  result.checks = {
    cssDeviceSize: result.media.deviceWidth && result.media.deviceHeight,
    cssResolution: result.media.resolutionLower && result.media.resolutionUpper,
    cssViewport: result.media.widthLower && result.media.widthUpper &&
      result.media.heightLower && result.media.heightUpper
  };
  result.baselineComparison = {status: 'not_verified', reason: 'external_native_baseline_missing'};
  if (baseline) {
    const checks = Object.fromEntries(['width', 'height', 'availWidth', 'availHeight',
      'availLeft', 'availTop'].map(key => [key, result.screen[key] === baseline.screen[key]]));
    checks.devicePixelRatio = Math.abs(devicePixelRatio -
      baseline.deviceScaleFactor * baseline.pageZoom) < 0.00001;
    result.baselineComparison = {status: 'compared_not_attested',
      checks, matched: Object.values(checks).every(Boolean)};
  }
  return result;
};
