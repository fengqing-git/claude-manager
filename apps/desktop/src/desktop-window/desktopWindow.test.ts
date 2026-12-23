import { afterEach, describe, expect, it, vi } from 'vitest';
import { DesktopWindow, startDesktopWindow } from './desktopWindow';
import { encodeFrame } from './harness/frameEncoder';
import type { DesktopHost } from './host';
import type { InputMessage, Platform } from './protocol';
import type { Layer, Renderer } from './renderer';
import type { MountedSession } from './session/sessionSlot';

function setup(topInset = 0, show?: MountedSession['show']) {
  const canvas = document.createElement('canvas');
  const field = document.createElement('textarea');
  canvas.tabIndex = -1;
  document.body.append(canvas, field);
  const calls: (InputMessage[] | string)[] = [];
  let send: (message: unknown) => void = () => {};
  let answer: () => void = () => {};
  const host: DesktopHost = {
    attach: (onMessage) => {
      send = onMessage;
      return new Promise((resolve) => {
        answer = () => resolve({ platform: 'macos', app: 'claude', window: 1, topInset });
      });
    },
    frameDone: vi.fn(async () => {}),
    input: async (events) => {
      calls.push(structuredClone(events));
    },
    paste: async () => {
      calls.push('paste');
    },
    windowCommand: async (command) => {
      calls.push(command);
    },
    title: async () => 'Claude',
    picker: {
      places: vi.fn(() => new Promise<never>(() => {})),
      list: vi.fn(() => new Promise<never>(() => {})),
      linuxList: vi.fn(() => new Promise<never>(() => {})),
      makeFolder: vi.fn(() => new Promise<never>(() => {})),
      browse: vi.fn(async () => null),
      answer: vi.fn(async () => {}),
    },
    endSession: vi.fn(async () => {}),
    sound: {
      attach: vi.fn(async () => {}),
      report: vi.fn(async () => {}),
      mute: vi.fn(async () => {}),
    },
  };
  vi.spyOn(console, 'error').mockImplementation(() => {});
  const titleBar = document.createElement('div');
  titleBar.hidden = true;
  const session = document.createElement('div');
  session.hidden = true;
  document.body.append(titleBar, session);
  const started = startDesktopWindow({
    host,
    canvas,
    field,
    titleBar,
    session,
    loadSession: async () => () => ({ show: show ?? (() => {}) }),
  });
  return {
    canvas,
    field,
    titleBar,
    session,
    host,
    calls,
    started,
    send: (message: unknown) => send(message),
    answer: () => answer(),
  };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

afterEach(() => {
  document.body.replaceChildren();
});

describe('startDesktopWindow', () => {
  it('handles what the shell sent before it answered the attach', async () => {
    const { host, send, answer, started } = setup();
    send({
      type: 'surface',
      id: 1,
      role: 'toplevel',
      parent: null,
      x: 0,
      y: 0,
      width: 4,
      height: 4,
    });
    send(
      encodeFrame({ id: 1, serial: 3, scale: 1, width: 4, height: 4 }, [
        { x: 0, y: 0, width: 1, height: 1, pixels: new Uint8Array(4) },
      ]),
    );
    expect(host.frameDone).not.toHaveBeenCalled();
    answer();
    const desktop = await started;
    expect(host.frameDone).toHaveBeenCalledWith(1, 3, {
      work: expect.any(Number),
      paint: null,
      paintSerial: null,
    });
    expect(desktop.surfaces.get(1)?.geometry).toMatchObject({ width: 4, height: 4 });
  });

  it('says whose computer a linked window shows before it draws any of it', async () => {
    const show = vi.fn();
    const { session, send, answer, started } = setup(0, show);
    const linked = { type: 'linked', label: 'Ada', language: 'en', platform: 'macos' };
    send(linked);
    answer();
    await started;
    expect(session.hidden).toBe(false);
    expect(session.dataset.bar).toBe('linked');
    await flush();
    expect(show.mock.calls).toEqual([[linked]]);
  });

  it('pastes from the Edit menu through the shell, once', async () => {
    const { calls, answer, started } = setup();
    answer();
    await started;
    const paste = new Event('paste', { cancelable: true, bubbles: true });
    document.body.dispatchEvent(paste);
    await flush();
    expect(paste.defaultPrevented).toBe(true);
    expect(calls).toEqual(['paste']);
  });

  it('shows the cursor Linux asks for and ignores one it does not know', async () => {
    const { canvas, send, answer, started } = setup();
    answer();
    await started;
    send({ type: 'cursor', shape: 'text' });
    send({ type: 'cursor', shape: 'url(x.png), auto' });
    expect(canvas.style.cursor).toBe('text');
  });

  it('gives the keyboard to the hidden field only while Linux has a text field', async () => {
    const { canvas, field, send, answer, started } = setup();
    answer();
    await started;
    send({ type: 'focus', focused: true });
    expect(document.activeElement).toBe(canvas);
    send({ type: 'text_input', id: 1, active: true, x: 10, y: 20, width: 1, height: 16 });
    expect(document.activeElement).toBe(field);
    send({ type: 'text_input', id: 1, active: false, x: 0, y: 0, width: 0, height: 0 });
    expect(document.activeElement).toBe(canvas);
  });
});

describe('Linux’s sound', () => {
  const said = { type: 'sound', audible: false, muted: false, language: 'en', platform: 'macos' };

  function soundingWindow(attachSound = async () => {}, platform: Platform = 'macos') {
    const topInset = platform === 'macos' ? 28 : 0;
    const { host, canvas, field, titleBar } = setup(topInset);
    vi.mocked(host.sound.attach).mockImplementation(attachSound);
    const mute = document.createElement('button');
    mute.hidden = true;
    document.body.append(mute);
    const renderer: Renderer = {
      kind: 'webgl2',
      maxSide: 16_384,
      resize: () => true,
      upload: () => {},
      remove: () => {},
      draw: () => {},
    };
    const desktop = new DesktopWindow(
      { platform, app: 'chrome', window: 1, topInset },
      { host, canvas, field, titleBar, mute },
      renderer,
    );
    return { desktop, host, mute, canvas };
  }

  it('is asked for only once the window has its place in the shell', async () => {
    const { host, answer, started } = setup();
    await flush();
    expect(host.sound.attach).not.toHaveBeenCalled();
    answer();
    await started;
    expect(host.sound.attach).toHaveBeenCalledTimes(1);
  });

  it('is muted from the strip, which has the button for as long as it is there', async () => {
    const { desktop, host, mute } = soundingWindow();
    expect(mute.hidden).toBe(true);
    desktop.handle(said);
    expect(mute.hidden).toBe(false);
    mute.click();
    expect(host.sound.mute).toHaveBeenCalledWith(true);
    desktop.handle({ type: 'inset', topInset: 0 });
    expect(mute.hidden).toBe(true);
    desktop.handle({ type: 'inset', topInset: 28, hasButtons: true });
    expect(mute.hidden).toBe(false);
  });

  it('has no button over full screen on Windows, which the shell tells', () => {
    const { desktop, mute } = soundingWindow(undefined, 'windows');
    desktop.handle({ ...said, audible: true, platform: 'windows' });
    expect(mute.hidden).toBe(false);
    desktop.handle({ type: 'inset', topInset: 0, hasButtons: false, isFullscreen: true });
    expect(mute.hidden).toBe(true);
    desktop.handle({ type: 'inset', topInset: 0, hasButtons: false, isFullscreen: false });
    expect(mute.hidden).toBe(false);
  });

  it('has a button in the ink that stands out from the toplevel, not from a menu', () => {
    const { desktop, mute } = soundingWindow();
    const row = (id: number, value: number) =>
      encodeFrame({ id, serial: 1, scale: 1, width: 64, height: 4 }, [
        { x: 0, y: 0, width: 64, height: 1, pixels: new Uint8Array(256).fill(value) },
      ]);
    desktop.handle(row(1, 255));
    expect(mute.dataset.ink).toBe('dark');
    desktop.handle(row(2, 0));
    expect(mute.dataset.ink).toBe('dark');
    desktop.handle(row(1, 0));
    expect(mute.dataset.ink).toBe('light');
  });

  it('is missed by nothing else in the window', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { desktop, host } = soundingWindow(async () => {
      throw new Error('unknown command');
    });
    await flush();
    expect(warn).toHaveBeenCalledTimes(1);
    desktop.handle(
      encodeFrame({ id: 1, serial: 3, scale: 1, width: 4, height: 4 }, [
        { x: 0, y: 0, width: 1, height: 1, pixels: new Uint8Array(4) },
      ]),
    );
    expect(host.frameDone).toHaveBeenCalledWith(1, 3, expect.anything());
  });
});

describe('the title strip', () => {
  function recordingRenderer() {
    const drawn: Layer[][] = [];
    const renderer: Renderer = {
      kind: 'webgl2',
      maxSide: 16_384,
      resize: () => true,
      upload: () => {},
      remove: () => {},
      draw: (layers) => drawn.push(structuredClone([...layers])),
    };
    return { renderer, drawn };
  }

  function windowWithPixels(topInset: number) {
    const { host, canvas, field, titleBar } = setup(topInset);
    const { renderer, drawn } = recordingRenderer();
    const desktop = new DesktopWindow(
      { platform: 'macos', app: 'claude', window: 1, topInset },
      { host, canvas, field, titleBar },
      renderer,
    );
    desktop.handle({
      type: 'surface',
      id: 1,
      role: 'toplevel',
      parent: null,
      x: 0,
      y: 0,
      width: 400,
      height: 300,
    });
    desktop.handle(
      encodeFrame({ id: 1, serial: 1, scale: 2, width: 4, height: 4 }, [
        { x: 0, y: 0, width: 1, height: 1, pixels: new Uint8Array(4) },
      ]),
    );
    return { desktop, drawn, field, titleBar };
  }

  it('draws every surface below it over an opaque backdrop of the toplevel’s edge', async () => {
    const { host, canvas, field, titleBar } = setup(28);
    const { renderer, drawn } = recordingRenderer();
    const desktop = new DesktopWindow(
      { platform: 'macos', app: 'claude', window: 1, topInset: 28 },
      { host, canvas, field, titleBar },
      renderer,
    );
    desktop.painter.draw();
    expect(drawn.at(-1)).toEqual([]);
    desktop.handle({
      type: 'surface',
      id: 1,
      role: 'toplevel',
      parent: null,
      x: 0,
      y: 0,
      width: 4,
      height: 4,
    });
    desktop.handle({
      type: 'surface',
      id: 2,
      role: 'popup',
      parent: 1,
      x: 1,
      y: 2,
      width: 2,
      height: 2,
    });
    for (const id of [1, 2]) {
      desktop.handle(
        encodeFrame({ id, serial: 1, scale: 2, width: 4, height: 4 }, [
          { x: 0, y: 0, width: 1, height: 1, pixels: new Uint8Array(4) },
        ]),
      );
    }
    desktop.painter.draw();
    expect(drawn.at(-1)).toEqual([
      { id: 1, x: 0, y: 0, scale: 2, backdrop: true },
      { id: 1, x: 0, y: 0, scale: 2, band: 28 },
      { id: 1, x: 0, y: 28, scale: 2 },
      { id: 2, x: 1, y: 30, scale: 2 },
    ]);
    expect(titleBar.hidden).toBe(false);
    expect(titleBar.style.height).toBe('28px');
  });

  it('places the field where the person clicked until Linux says where its caret is', async () => {
    const { canvas, field, send, answer, started } = setup(28);
    answer();
    await started;
    canvas.dispatchEvent(
      new MouseEvent('pointerdown', { clientX: 500, clientY: 640, button: 0, buttons: 1 }),
    );
    send({ type: 'text_input', id: 1, active: true, x: 0, y: 0, width: 0, height: 0 });
    expect(field.style.transform).toMatch(/^translate\(500px, 631px\)/);
  });

  it('puts the input method’s field on the caret below the strip', async () => {
    const { field, send, answer, started } = setup(28);
    answer();
    await started;
    send({
      type: 'surface',
      id: 1,
      role: 'toplevel',
      parent: null,
      x: 0,
      y: 0,
      width: 400,
      height: 300,
    });
    send({ type: 'text_input', id: 1, active: true, x: 10, y: 20, width: 1, height: 16 });
    expect(field.style.transform).toMatch(/^translate\(10px, 48px\)/);
  });

  it('stays hidden on Windows, which has no strip, and still draws the backdrop', async () => {
    const { desktop, drawn, titleBar } = windowWithPixels(0);
    desktop.painter.draw();
    expect(titleBar.hidden).toBe(true);
    expect(drawn.at(-1)).toEqual([
      { id: 1, x: 0, y: 0, scale: 2, backdrop: true },
      { id: 1, x: 0, y: 0, scale: 2 },
    ]);
  });

  it('goes away in full screen and comes back after, moving everything with it', async () => {
    const { desktop, drawn, field, titleBar } = windowWithPixels(28);
    desktop.handle({ type: 'text_input', id: 1, active: true, x: 10, y: 20, width: 1, height: 16 });
    desktop.handle({ type: 'inset', topInset: 0 });
    desktop.painter.draw();
    expect(titleBar.hidden).toBe(true);
    expect(field.style.transform).toMatch(/^translate\(10px, 20px\)/);
    expect(drawn.at(-1)?.map((layer) => [layer.y, layer.band])).toEqual([
      [0, undefined],
      [0, undefined],
    ]);

    desktop.handle({ type: 'inset', topInset: 28 });
    desktop.painter.draw();
    expect(titleBar.hidden).toBe(false);
    expect(titleBar.style.height).toBe('28px');
    expect(desktop.topInset).toBe(28);
    expect(field.style.transform).toMatch(/^translate\(10px, 48px\)/);
    expect(drawn.at(-1)?.map((layer) => [layer.y, layer.band])).toEqual([
      [0, undefined],
      [0, 28],
      [28, undefined],
    ]);
  });

  it('leaves room for the traffic lights only where they are', async () => {
    const room = () => document.documentElement.style.getPropertyValue('--window-buttons');
    const { desktop } = windowWithPixels(28);
    expect(room()).toBe('78px');
    // Full screen with the app's bar: a strip without them.
    desktop.handle({ type: 'inset', topInset: 28, hasButtons: false });
    expect(room()).toBe('0px');
    desktop.handle({ type: 'inset', topInset: 28, hasButtons: true });
    expect(room()).toBe('78px');
  });

  it('ignores an inset it cannot trust', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { desktop, titleBar } = windowWithPixels(28);
    desktop.handle({ type: 'inset', topInset: -28 });
    desktop.handle({ type: 'inset', topInset: 9999 });
    expect(desktop.topInset).toBe(28);
    expect(titleBar.hidden).toBe(false);
    expect(warn).toHaveBeenCalled();
  });
});
