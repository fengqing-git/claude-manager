const assert = require('node:assert/strict');
const fs = require('node:fs');
const test = require('node:test');
const vm = require('node:vm');
const path = require('node:path');

const source = fs.readFileSync(path.join(__dirname, 'native_click_contract.js'), 'utf8');
const probe = fs.readFileSync(path.join(__dirname, 'probe.js'), 'utf8');

function fixture(zoom = 1, scale = 2) {
  class Iframe {}
  const baseline = {kind: 'cm-native-screen-baseline-v1',
    screen: {width: 3024, height: 1964, availWidth: 3024, availHeight: 1878,
      availLeft: -1512, availTop: 38}, deviceScaleFactor: scale, pageZoom: zoom,
    contentBounds: {x: -1438, y: 108, width: 1234, height: 716}};
  const context = vm.createContext({devicePixelRatio: scale * zoom,
    visualViewport: {scale: 1}, HTMLIFrameElement: Iframe,
    getComputedStyle: () => ({transform: 'none'}),
    document: {querySelector: selector => selector === '[data-cm-target="2"]' ?
      {getBoundingClientRect: () => ({left: 300, top: 80, width: 160, height: 40})} : null}});
  vm.runInContext(probe, context);
  vm.runInContext(source, context);
  return {context, Iframe, baseline};
}

test('uses external native content origin without reading a virtual Screen tuple', () => {
  const {context, baseline} = fixture();
  Object.defineProperty(context, 'screen', {get() {throw Error('Do not infer native bounds from page getters');}});
  const contract = context.cmAccountScreenExpectedClick(2, baseline.contentBounds, baseline);
  assert.equal(contract.nativePoint.x, -1058);
  assert.equal(contract.nativePoint.y, 208);
  assert.equal(contract.expectedEvent.screenX, -1058);
  assert.equal(contract.expectedEvent.screenY, 208);
  assert.equal(contract.fitScale, undefined);
  assert.equal(contract.virtualViewport, undefined);
});

test('page zoom affects screen DIP while client CSS coordinates stay invariant', () => {
  const {context, baseline} = fixture(1.25);
  const contract = context.cmAccountScreenExpectedClick(2, baseline.contentBounds, baseline);
  assert.equal(contract.expectedEvent.clientX, 380);
  assert.equal(contract.expectedEvent.screenX, -963);
  assert.equal(contract.expectedEvent.screenY, 233);
  assert.equal(contract.nativePoint.x, -963);
  assert.equal(contract.nativePoint.y, 233);
});

test('fullscreen uses its measured native bounds without a synthetic toolbar inset', () => {
  const {context, baseline} = fixture();
  baseline.contentBounds = {x: 0, y: 0, width: 3024, height: 1964};
  const contract = context.cmAccountScreenExpectedClick(2, baseline.contentBounds, baseline);
  assert.equal(contract.nativePoint.x, 380);
  assert.equal(contract.expectedEvent.screenY, 100);
});

test('child contract separates local client coordinates from root screen position', () => {
  const {context, Iframe, baseline} = fixture(1.25);
  const iframe = new Iframe();
  iframe.clientLeft = 3;
  iframe.clientTop = 3;
  iframe.getBoundingClientRect = () => ({left: 200, top: 300});
  const contract = context.cmAccountScreenExpectedChildClick(
    {targetIndex: 2, expectedEvent: {clientX: 100, clientY: 50}}, iframe,
    baseline.contentBounds, baseline);
  assert.equal(contract.expectedEvent.clientX, 100);
  assert.equal(contract.expectedEvent.clientY, 50);
  assert.equal(contract.expectedEvent.screenX, -1059.25);
  assert.equal(contract.expectedEvent.screenY, 549.25);
  assert.equal(contract.nativePoint.x, -1059.25);
  assert.equal(contract.nativePoint.y, 549.25);
});

test('validation rejects virtual coordinates, untrusted events and changed driver bounds', () => {
  const {context, baseline} = fixture();
  const contract = context.cmAccountScreenExpectedClick(2, baseline.contentBounds, baseline);
  const expected = {...contract.expectedEvent};
  assert.equal(context.cmAccountScreenValidateNativeClick(expected, contract).passed, true);
  assert.equal(context.cmAccountScreenValidateNativeClick({...expected, trusted: false}, contract).passed, false);
  assert.equal(context.cmAccountScreenValidateNativeClick({...expected, targetIndex: 1}, contract).passed, false);
  assert.equal(context.cmAccountScreenValidateNativeClick({...expected, screenX: 380}, contract).passed, false);
  assert.throws(() => context.cmAccountScreenExpectedClick(2, {...baseline.contentBounds, x: 0}, baseline));
  assert.throws(() => context.cmAccountScreenExpectedClick('2', baseline.contentBounds, baseline));
  assert.throws(() => context.cmAccountScreenExpectedClick(2, baseline.contentBounds));
});

test('Retina backing scale changes DPR but never doubles native DIP pointer positions', () => {
  const a = fixture(1.25, 1), b = fixture(1.25, 2);
  const first = a.context.cmAccountScreenExpectedClick(2, a.baseline.contentBounds, a.baseline);
  const second = b.context.cmAccountScreenExpectedClick(2, b.baseline.contentBounds, b.baseline);
  assert.equal(first.nativePoint.x, second.nativePoint.x);
  assert.equal(first.nativePoint.y, second.nativePoint.y);
  b.context.devicePixelRatio = 2;
  assert.throws(() => b.context.cmAccountScreenExpectedClick(2, b.baseline.contentBounds, b.baseline), /DPR/);
});

test('a global named baseline is not accepted as explicit native driver geometry', () => {
  const {context, baseline} = fixture();
  context.cmAccountScreenNativeBaseline = baseline;
  assert.throws(() => context.cmAccountScreenExpectedClick(2, baseline.contentBounds), /explicit/);
  for (const invalid of [{...baseline, kind: 'page-claimed'}, {...baseline, pageZoom: true},
    {...baseline, deviceScaleFactor: Infinity}, {...baseline, unknown: 1},
    {...baseline, screen: {...baseline.screen, width: 3024.5}}]) {
    assert.throws(() => context.cmAccountScreenReadBaseline(invalid));
  }
});

test('missing content geometry, invisible targets and pinch scale remain failures', () => {
  const {context, baseline} = fixture();
  const withoutBounds = {...baseline};
  delete withoutBounds.contentBounds;
  assert.throws(() => context.cmAccountScreenExpectedClick(2, baseline.contentBounds, withoutBounds));
  const small = {...baseline, contentBounds: {...baseline.contentBounds, width: 50}};
  assert.throws(() => context.cmAccountScreenExpectedClick(2, small.contentBounds, small), /outside/);
  context.visualViewport.scale = 1.2;
  assert.throws(() => context.cmAccountScreenExpectedClick(2, baseline.contentBounds, baseline), /pinch/);
});

function probeFixture() {
  const {context, baseline} = fixture(1.25);
  const elements = new Set();
  let permissionCalls = 0;
  context.window = context;
  context.top = context;
  context.screen = {...baseline.screen, colorDepth: 30, pixelDepth: 30, isExtended: true,
    orientation: {type: 'landscape-primary', angle: 0}};
  Object.assign(context, {innerWidth: 987, innerHeight: 573, outerWidth: 1250, outerHeight: 788,
    screenX: -1446, screenLeft: -1446, screenY: 44, screenTop: 44,
    setTimeout, clearTimeout, matchMedia: () => ({matches: true}),
    navigator: {permissions: {query: () => {permissionCalls++; throw Error('Unexpected permission request');}}}});
  context.document.body = {append: element => elements.add(element)};
  context.document.createElement = tag => {
    const element = {style: {}, width: 300, height: 150,
      getBoundingClientRect: () => tag === 'canvas' ? {width: 96, height: 48} : {width: 987.2, height: 572.8},
      remove: () => elements.delete(element)};
    element.getContext = () => ({fillRect() {}, getImageData: () => ({width: element.width,
      height: element.height, data: {byteLength: element.width * element.height * 4}})});
    return element;
  };
  context.ResizeObserver = class {
    constructor(callback) {this.callback = callback;}
    observe(target, options) {
      assert.equal(options.box, 'device-pixel-content-box');
      this.callback([{target, devicePixelContentBoxSize: [{inlineSize: 240, blockSize: 120}]}]);
    }
    disconnect() {}
  };
  return {context, baseline, elements, permissionCalls: () => permissionCalls};
}

test('native probe retains raw host readings and real pixel-box output without a baseline', async () => {
  const {context, baseline, elements, permissionCalls} = probeFixture();
  context.cmAccountScreenNativeBaseline = baseline;
  const result = await context.cmAccountScreenProbe();
  assert.equal(result.kind, 'cm-screen-native-v2');
  assert.equal(result.screen.width, 3024);
  assert.equal(result.screen.availTop, 38);
  assert.equal(result.screen.colorDepth, 30);
  assert.equal(result.screen.isExtended, true);
  assert.equal(result.window.screenX, -1446);
  assert.equal(result.window.devicePixelRatio, 2.5);
  assert.equal(result.canvas.backing.width, 240);
  assert.equal(result.canvas.pixelRead.byteLength, 115200);
  assert.equal(result.baselineComparison.status, 'not_verified');
  assert.equal(permissionCalls(), 0);
  assert.equal(elements.size, 0);
});

test('a mismatching supplied baseline is recorded without rewriting observations', async () => {
  const {context, baseline, elements} = probeFixture();
  baseline.screen.width = 1280;
  baseline.screen.availWidth = 1280;
  const result = await context.cmAccountScreenProbe({nativeBaseline: baseline});
  assert.equal(result.screen.width, 3024);
  assert.equal(result.baselineComparison.matched, false);
  assert.equal(result.baselineComparison.status, 'compared_not_attested');
  assert.equal(result.canvas.devicePixelContentBox.width, 240);
  assert.equal(elements.size, 0);
});
