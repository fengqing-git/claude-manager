import { describe, expect, it, vi } from 'vitest';
import type { PickerMessage } from '../protocol';
import { type MountOptions, PickerSlot } from './pickerSlot';
import type { PickerHost } from './pickerWire';

function message(request: number): PickerMessage {
  return {
    type: 'picker',
    request,
    title: '',
    acceptLabel: null,
    multiple: false,
    language: 'zh-TW',
    platform: 'macos',
  };
}

function setup() {
  const host = { answer: vi.fn(async () => {}) } as unknown as PickerHost;
  const shown: number[] = [];
  const hidden: number[] = [];
  let mount: MountOptions | null = null;
  let finishLoad: () => void = () => {};
  const load = vi.fn(
    () =>
      new Promise<
        (options: MountOptions) => { show(m: PickerMessage): void; hide(r: number): void }
      >((resolve) => {
        finishLoad = () =>
          resolve((options) => {
            mount = options;
            return {
              show: (m) => shown.push(m.request),
              hide: (request) => hidden.push(request),
            };
          });
      }),
  );
  const onOpen = vi.fn();
  const onGone = vi.fn();
  const slot = new PickerSlot({ host, onOpen, onGone, load });
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
  return {
    slot,
    host,
    load,
    onOpen,
    onGone,
    shown,
    hidden,
    flush,
    loaded: async () => {
      finishLoad();
      await flush();
    },
    mount: () => mount,
  };
}

describe('the window’s folder picker', () => {
  it('loads its code on the first request only and shows one picker at a time', async () => {
    const { slot, load, onOpen, shown, loaded, flush } = setup();
    slot.open(message(1));
    expect(slot.isOpen).toBe(true);
    expect(onOpen).toHaveBeenCalledTimes(1);
    await loaded();
    slot.open(message(1));
    slot.open(message(2));
    await flush();
    expect(load).toHaveBeenCalledTimes(1);
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(shown).toEqual([1, 2]);
  });

  it('never shows a picker the shell closed while its code loaded', async () => {
    const { slot, onGone, shown, loaded } = setup();
    slot.open(message(1));
    slot.closed(1);
    expect(slot.isOpen).toBe(false);
    expect(slot.isShown).toBe(false);
    expect(onGone).toHaveBeenCalledTimes(1);
    await loaded();
    expect(shown).toEqual([]);
  });

  it('keeps the focus with the sheet until it has left the screen', async () => {
    const { slot, onGone, hidden, loaded, flush, mount } = setup();
    slot.open(message(4));
    await loaded();
    slot.closed(3);
    expect(slot.isOpen).toBe(true);
    mount()?.onDone(4);
    await flush();
    expect(hidden).toEqual([4]);
    expect(slot.isOpen).toBe(false);
    expect(slot.isShown).toBe(true);
    expect(onGone).not.toHaveBeenCalled();
    mount()?.onGone(4);
    expect(slot.isShown).toBe(false);
    expect(onGone).toHaveBeenCalledTimes(1);
  });

  it('answers that nothing was chosen when the picker cannot load, so Linux never waits', async () => {
    const host = { answer: vi.fn(async () => {}) } as unknown as PickerHost;
    const onGone = vi.fn();
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const slot = new PickerSlot({
      host,
      onOpen: () => {},
      onGone,
      load: () => Promise.reject(new Error('chunk missing')),
    });
    slot.open(message(9));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(host.answer).toHaveBeenCalledWith(9, { kind: 'cancel' });
    expect(slot.isOpen).toBe(false);
    expect(onGone).toHaveBeenCalled();
  });
});
