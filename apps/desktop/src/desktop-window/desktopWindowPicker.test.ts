import { afterEach, describe, expect, it, vi } from 'vitest';
import { startDesktopWindow } from './desktopWindow';
import type { DesktopHost } from './host';
import type { MountOptions, MountPicker } from './picker/pickerSlot';
import type { InputMessage } from './protocol';

// The folder picker covers the window: while it is open nothing reaches Linux, and the page's
// own focus and event rules leave the picker's controls alone.

const PICKER = {
  type: 'picker',
  request: 5,
  title: 'Select a folder',
  acceptLabel: null,
  multiple: false,
  language: 'zh-TW',
  platform: 'macos',
};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

async function setup() {
  const canvas = document.createElement('canvas');
  const field = document.createElement('textarea');
  canvas.tabIndex = -1;
  document.body.append(canvas, field);
  const calls: (InputMessage[] | string)[] = [];
  let send: (message: unknown) => void = () => {};
  const host: DesktopHost = {
    attach: async (onMessage) => {
      send = onMessage;
      return { platform: 'macos', app: 'claude', window: 1, topInset: 0 };
    },
    frameDone: async () => {},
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
      places: () => new Promise<never>(() => {}),
      list: () => new Promise<never>(() => {}),
      linuxList: () => new Promise<never>(() => {}),
      makeFolder: () => new Promise<never>(() => {}),
      browse: async () => null,
      answer: vi.fn(async () => {}),
    },
    endSession: async () => {},
    sound: { attach: async () => {}, report: async () => {}, mute: async () => {} },
  };
  // The sheet stands in as one text field, the way the picker's own fields take keys.
  const sheet = document.createElement('input');
  let mounted: MountOptions | null = null;
  const loadPicker = async (): Promise<MountPicker> => (options) => {
    mounted = options;
    return {
      show: () => {
        document.body.append(sheet);
        sheet.focus();
      },
      hide: () => {},
    };
  };
  vi.spyOn(console, 'error').mockImplementation(() => {});
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  const desktop = await startDesktopWindow({ host, canvas, field, loadPicker });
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
  return {
    desktop,
    canvas,
    field,
    sheet,
    calls,
    send: (message: unknown) => send(message),
    sheetGone: () => {
      sheet.remove();
      mounted?.onGone(PICKER.request);
    },
    done: () => mounted?.onDone(PICKER.request),
  };
}

function key(type: 'keydown' | 'keyup', code: string, options: KeyboardEventInit = {}) {
  const event = new KeyboardEvent(type, {
    code,
    key: code.replace(/^Key/, '').toLowerCase(),
    bubbles: true,
    cancelable: true,
    ...options,
  });
  (document.activeElement ?? document.body).dispatchEvent(event);
  return event;
}

const events = (calls: (InputMessage[] | string)[]): (InputMessage | string)[] =>
  calls.flatMap((call): (InputMessage | string)[] => (typeof call === 'string' ? [call] : call));

afterEach(() => {
  document.body.replaceChildren();
});

describe('a window with the folder picker open', () => {
  it('lets go of what Linux holds and then sends it nothing', async () => {
    const { send, calls } = await setup();
    key('keydown', 'KeyA');
    await flush();
    calls.length = 0;

    send(PICKER);
    await flush();
    expect(events(calls)).toEqual([{ type: 'key', code: 30, pressed: false }]);
    calls.length = 0;

    const typed = key('keydown', 'KeyB');
    key('keyup', 'KeyB');
    const paste = new Event('paste', { bubbles: true, cancelable: true });
    document.activeElement?.dispatchEvent(paste);
    await flush();
    expect(events(calls)).toEqual([]);
    expect(typed.defaultPrevented).toBe(false);
    expect(paste.defaultPrevented).toBe(false);
  });

  it('still closes, hides or quits the window from the keyboard', async () => {
    const { send, calls } = await setup();
    send(PICKER);
    await flush();
    const close = key('keydown', 'KeyW', { metaKey: true });
    const paste = key('keydown', 'KeyV', { metaKey: true });
    await flush();
    expect(close.defaultPrevented).toBe(true);
    expect(paste.defaultPrevented).toBe(false);
    expect(events(calls)).toEqual(['close']);
  });

  it('keeps the focus on the picker and the picker’s fields their own text menus', async () => {
    const { send, sheet, canvas } = await setup();
    send(PICKER);
    await flush();
    expect(document.activeElement).toBe(sheet);
    sheet.blur();
    sheet.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
    await flush();
    expect(document.activeElement).not.toBe(canvas);

    document.body.append(sheet);
    const menu = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    sheet.dispatchEvent(menu);
    expect(menu.defaultPrevented).toBe(false);
    const select = new Event('selectstart', { bubbles: true, cancelable: true });
    sheet.dispatchEvent(select);
    expect(select.defaultPrevented).toBe(false);
    const elsewhere = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    canvas.dispatchEvent(elsewhere);
    expect(elsewhere.defaultPrevented).toBe(true);
  });

  it('gives Linux the keyboard back once the sheet has gone', async () => {
    const { send, calls, canvas, sheetGone, desktop } = await setup();
    send(PICKER);
    await flush();
    send({ type: 'picker_closed', request: PICKER.request });
    expect(desktop.isPickerOpen).toBe(false);
    // Keys go to Linux at once, while the sheet still fades.
    key('keydown', 'KeyC');
    await flush();
    expect(events(calls)).toEqual([
      { type: 'key', code: 46, pressed: true, time: expect.any(Number) },
    ]);
    expect(document.activeElement).not.toBe(canvas);
    sheetGone();
    expect(document.activeElement).toBe(canvas);
  });

  it('closes when the picker itself is done', async () => {
    const { send, done, desktop } = await setup();
    send(PICKER);
    await flush();
    expect(desktop.isPickerOpen).toBe(true);
    done();
    expect(desktop.isPickerOpen).toBe(false);
  });
});
