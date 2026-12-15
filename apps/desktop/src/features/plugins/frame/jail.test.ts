import { beforeAll, describe, expect, it, vi } from 'vitest';
import jail from '../../../../src-tauri/src/plugin_ui/jail.js?raw';

// The shell's script for plugin pages (src-tauri plugin_ui/jail.js), run here as a plugin page's
// first script on Windows' address for it. WebRTC is gone, and no frame can come to be: a fresh
// blank frame would hand the page an untouched RTCPeerConnection.

declare const jsdom: { reconfigure(options: { url: string }): void };

const appendChild = Node.prototype.appendChild;
let early: HTMLIFrameElement;

beforeAll(() => {
  jsdom.reconfigure({ url: 'http://cmplugin.localhost/weather/ui/index.html' });
  // Made before the jail runs, as nothing a page does can be.
  early = document.createElement('iframe');
  Object.assign(window, {
    RTCPeerConnection: class {},
    webkitRTCPeerConnection: class {},
    RTCDataChannel: class {},
  });
  new Function(jail)();
});

const frames = () => document.querySelectorAll('iframe, frame, object, embed').length;

describe('in a plugin page', () => {
  it('takes WebRTC away', () => {
    expect('RTCPeerConnection' in window).toBe(false);
    expect('webkitRTCPeerConnection' in window).toBe(false);
    expect('RTCDataChannel' in window).toBe(false);
  });

  it('makes no frame element, however it is named', () => {
    for (const name of ['iframe', 'IFRAME', 'frame', 'object', 'embed', 'frameset', 'portal']) {
      expect(() => document.createElement(name), name).toThrow(DOMException);
    }
    expect(() => document.createElementNS('http://www.w3.org/1999/xhtml', 'html:iframe')).toThrow(
      DOMException,
    );
    expect(document.createElement('div').localName).toBe('div');
  });

  it('parses text without its frames', () => {
    const host = document.createElement('div');
    document.body.append(host);
    host.innerHTML = '<p>kept</p><iframe src="about:blank"></iframe><object></object>';
    expect(host.innerHTML).toBe('<p>kept</p>');
    host.insertAdjacentHTML('beforeend', '<embed><span>also</span>');
    expect(host.querySelector('embed')).toBeNull();
    expect(host.querySelector('span')?.textContent).toBe('also');
    const child = host.querySelector('p');
    if (child) child.outerHTML = '<iframe></iframe><b>swapped</b>';
    expect(host.querySelector('b')?.textContent).toBe('swapped');
    const fragment = document.createRange().createContextualFragment('<iframe></iframe><i>x</i>');
    expect(fragment.querySelector('iframe')).toBeNull();
    const parsed = new DOMParser().parseFromString('<iframe></iframe><u>y</u>', 'text/html');
    expect(parsed.querySelector('iframe')).toBeNull();
    const template = document.createElement('template');
    template.innerHTML = '<iframe></iframe>';
    expect(template.content.querySelector('iframe')).toBeNull();
    expect(frames()).toBe(0);
    host.remove();
  });

  it('refuses document.write', () => {
    expect(() => document.write('<iframe></iframe>')).toThrow(DOMException);
    expect(() => document.writeln('x')).toThrow(DOMException);
  });

  it('puts no frame into the page, and one that exists leads nowhere', () => {
    expect(() => document.body.appendChild(early)).toThrow(DOMException);
    expect(() => document.body.append(early)).toThrow(DOMException);
    expect(() => document.body.replaceChildren(early)).toThrow(DOMException);
    expect(early.contentWindow).toBeNull();
    expect(early.contentDocument).toBeNull();
    expect(frames()).toBe(0);
  });

  it('makes no element that extends a frame', () => {
    class Frame extends HTMLIFrameElement {}
    expect(() => customElements.define('x-frame', Frame, { extends: 'iframe' })).toThrow(
      DOMException,
    );
  });

  it('removes a frame that got in some other way before the page sees it', async () => {
    // The page's own listener, ahead of the frame's load at the document.
    const seen = vi.fn();
    document.addEventListener('load', seen, true);
    // Inserted with the browser's own method, out of the page's reach; it loads at once.
    Reflect.apply(appendChild, document.body, [early]);
    expect(frames()).toBe(0);
    expect(seen).not.toHaveBeenCalled();
    await Promise.resolve();
    expect(frames()).toBe(0);
    document.removeEventListener('load', seen, true);
  });

  it('stays in place when the page replaces what it uses', () => {
    // Only what jsdom doesn't read itself: replacing `nodeType` would break its own selectors.
    const empty = () => document.createDocumentFragment();
    Element.prototype.querySelectorAll = () => empty().childNodes as never;
    Element.prototype.remove = () => {};
    Object.defineProperty(HTMLTemplateElement.prototype, 'content', {
      get: empty,
      configurable: true,
    });
    const host = document.createElement('div');
    host.innerHTML = '<iframe></iframe><p>kept</p>';
    expect([...host.childNodes].map((node) => node.nodeName)).toEqual(['P']);
  });
});
