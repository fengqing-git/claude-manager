import { afterEach, expect, it, vi } from 'vitest';
import { registerFrame } from './frameRegistry';

const cleanups: (() => void)[] = [];

afterEach(() => {
  for (const cleanup of cleanups.splice(0)) cleanup();
  document.body.replaceChildren();
});

function frame(): HTMLIFrameElement {
  const element = document.createElement('iframe');
  document.body.append(element);
  return element;
}

function post(data: unknown, source: Window | null) {
  window.dispatchEvent(new MessageEvent('message', { data, source }));
}

const CONNECT = { type: 'cm-plugin:connect', bridge: 1 };

it('connects the frame the app made, when its own window asks', () => {
  const element = frame();
  const connect = vi.fn();
  cleanups.push(registerFrame({ window: () => element.contentWindow, connect }));
  post(CONNECT, element.contentWindow);
  expect(connect).toHaveBeenCalledWith(element.contentWindow, 1);
});

it('ignores another frame, a frame inside, the app itself and other windows', () => {
  const element = frame();
  const other = frame();
  const inner = element.contentDocument?.createElement('iframe');
  if (inner) element.contentDocument?.body.append(inner);
  const connect = vi.fn();
  cleanups.push(registerFrame({ window: () => element.contentWindow, connect }));
  post(CONNECT, other.contentWindow);
  post(CONNECT, inner?.contentWindow ?? null);
  post(CONNECT, document.defaultView);
  post(CONNECT, null);
  expect(connect).not.toHaveBeenCalled();
});

it('ignores anything but a connect from the frame', () => {
  const element = frame();
  const connect = vi.fn();
  cleanups.push(registerFrame({ window: () => element.contentWindow, connect }));
  for (const data of [
    { type: 'cm-plugin:port', bridge: 1 },
    { type: 'cm-plugin:connect' },
    'cm-plugin:connect',
    null,
  ]) {
    post(data, element.contentWindow);
  }
  expect(connect).not.toHaveBeenCalled();
});

it('forgets a frame once it is gone, and keeps the others', () => {
  const gone = frame();
  const kept = frame();
  const connectGone = vi.fn();
  const connectKept = vi.fn();
  registerFrame({ window: () => gone.contentWindow, connect: connectGone })();
  cleanups.push(registerFrame({ window: () => kept.contentWindow, connect: connectKept }));
  post(CONNECT, gone.contentWindow);
  post(CONNECT, kept.contentWindow);
  expect(connectGone).not.toHaveBeenCalled();
  expect(connectKept).toHaveBeenCalledOnce();
});
