/* Expected positions come from native driver DIP bounds, never Screen getters. */
globalThis.cmAccountScreenExpectedScreenPoint = function (clientX, clientY, baseline) {
  cmAccountScreenReadBaseline(baseline);
  if (!baseline.contentBounds || ![clientX, clientY].every(Number.isFinite)) {
    throw new Error('Native content bounds and finite client coordinates are required');
  }
  if (globalThis.visualViewport && (!Number.isFinite(visualViewport.scale) ||
      Math.abs(visualViewport.scale - 1) > 0.001)) {
    throw new Error('Use page zoom with pinch scale reset to 1');
  }
  if (!Number.isFinite(devicePixelRatio) || devicePixelRatio <= 0 ||
      Math.abs(devicePixelRatio - baseline.deviceScaleFactor * baseline.pageZoom) > 0.00001) {
    throw new Error('Window DPR disagrees with the native display and page zoom');
  }
  return {x: baseline.contentBounds.x + clientX * baseline.pageZoom,
    y: baseline.contentBounds.y + clientY * baseline.pageZoom, pageZoom: baseline.pageZoom};
};

globalThis.cmAccountScreenExpectedClick = function (targetIndex, nativeContentBounds, baseline) {
  if (!Number.isInteger(targetIndex)) throw new Error('Unknown target index');
  const target = document.querySelector(`[data-cm-target="${targetIndex}"]`);
  if (!target) throw new Error('Unknown target index');
  const rect = target.getBoundingClientRect();
  const clientX = rect.left + rect.width / 2;
  const clientY = rect.top + rect.height / 2;
  return cmAccountScreenBuildClickContract(targetIndex, {clientX, clientY},
    {clientX, clientY}, nativeContentBounds, 'main', baseline);
};

globalThis.cmAccountScreenExpectedChildClick = function (childContract, iframe,
                                                        nativeContentBounds, baseline) {
  if (!(iframe instanceof HTMLIFrameElement)) throw new Error('An actual iframe is required');
  const style = getComputedStyle(iframe);
  if (style.transform !== 'none' ||
      (style.zoom !== undefined && !['1', 'normal'].includes(style.zoom))) {
    throw new Error('The baseline child fixture must use an untransformed iframe');
  }
  const rect = iframe.getBoundingClientRect();
  const client = childContract.expectedEvent;
  const root = {clientX: rect.left + iframe.clientLeft + client.clientX,
    clientY: rect.top + iframe.clientTop + client.clientY};
  return cmAccountScreenBuildClickContract(childContract.targetIndex, client, root,
    nativeContentBounds, 'child', baseline);
};

globalThis.cmAccountScreenBuildClickContract = function (targetIndex, client, root,
                                                       bounds, realm, baseline) {
  cmAccountScreenReadBaseline(baseline);
  if (!bounds || !baseline.contentBounds || !['x', 'y', 'width', 'height'].every(key =>
      Number.isFinite(bounds[key]) && bounds[key] === baseline.contentBounds[key]) ||
      bounds.width <= 0 || bounds.height <= 0) {
    throw new Error('The native content bounds must match the external baseline');
  }
  if (![client.clientX, client.clientY, root.clientX, root.clientY].every(Number.isFinite) ||
      !Number.isInteger(targetIndex)) throw new Error('Invalid native target coordinates');
  const expected = cmAccountScreenExpectedScreenPoint(root.clientX, root.clientY, baseline);
  if (root.clientX < 0 || root.clientY < 0 || root.clientX * baseline.pageZoom > bounds.width ||
      root.clientY * baseline.pageZoom > bounds.height) {
    throw new Error('The target is outside the native content viewport');
  }
  return {kind: 'cm-native-click-v2', realm, targetIndex,
    nativeContentBounds: {...bounds}, deviceScaleFactor: baseline.deviceScaleFactor,
    pageZoom: baseline.pageZoom, nativePoint: {x: expected.x, y: expected.y},
    expectedEvent: {targetIndex, trusted: true, actualHit: true,
      clientX: client.clientX, clientY: client.clientY,
      screenX: expected.x, screenY: expected.y},
    tolerance: {client: Math.max(1, 1 / baseline.pageZoom), screen: 1}};
};

globalThis.cmAccountScreenValidateNativeClick = function (event, contract) {
  const expected = contract.expectedEvent;
  const checks = {trusted: event.trusted === true, actualHit: event.actualHit === true,
    target: event.targetIndex === expected.targetIndex,
    clientX: Math.abs(event.clientX - expected.clientX) <= contract.tolerance.client,
    clientY: Math.abs(event.clientY - expected.clientY) <= contract.tolerance.client,
    screenX: Math.abs(event.screenX - expected.screenX) <= contract.tolerance.screen,
    screenY: Math.abs(event.screenY - expected.screenY) <= contract.tolerance.screen};
  return {passed: Object.values(checks).every(Boolean), checks};
};
