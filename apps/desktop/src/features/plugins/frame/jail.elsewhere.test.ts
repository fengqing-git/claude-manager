import { expect, it } from 'vitest';
import jail from '../../../../src-tauri/src/plugin_ui/jail.js?raw';

// The jail runs in every frame of every window; outside a plugin's page it does nothing.

it('leaves the app and other pages alone', () => {
  Object.assign(window, { RTCPeerConnection: class {} });
  new Function(jail)();
  expect('RTCPeerConnection' in window).toBe(true);
  const frame = document.createElement('iframe');
  document.body.append(frame);
  expect(frame.contentWindow).not.toBeNull();
  const host = document.createElement('div');
  host.innerHTML = '<iframe></iframe>';
  expect(host.querySelector('iframe')).not.toBeNull();
});
