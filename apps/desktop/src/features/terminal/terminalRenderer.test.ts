import type { Terminal } from '@xterm/xterm';
import { describe, expect, it, vi } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { syncRenderer } from './terminalRenderer';

const dispose = vi.fn();
/** What the latest WebGL renderer does when its context goes. */
const contextLoss = vi.hoisted(() => ({ handler: null as (() => void) | null }));

vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss(handler: () => void) {
      contextLoss.handler = handler;
    }
    dispose() {
      dispose();
    }
  },
}));

function fakeTerminal() {
  const loadAddon = vi.fn();
  return { terminal: { loadAddon } as unknown as Terminal, loadAddon };
}

describe('syncRenderer', () => {
  it('keeps the DOM renderer on macOS, where it draws text the way Terminal.app does', async () => {
    pretendPlatform('mac');
    const { terminal, loadAddon } = fakeTerminal();
    const refit = vi.fn();

    syncRenderer(terminal, false, () => true, refit);
    await vi.dynamicImportSettled();

    expect(loadAddon).not.toHaveBeenCalled();
    expect(refit).not.toHaveBeenCalled();
  });

  it('draws with WebGL on Windows and fits the grid again', async () => {
    pretendPlatform('windows');
    const { terminal, loadAddon } = fakeTerminal();
    const refit = vi.fn();

    syncRenderer(terminal, false, () => true, refit);

    await vi.waitFor(() => expect(loadAddon).toHaveBeenCalledOnce());
    expect(refit).toHaveBeenCalledOnce();
    syncRenderer(terminal, false, () => true, refit);
    await vi.dynamicImportSettled();
    expect(loadAddon).toHaveBeenCalledOnce();
  });

  it('leaves a terminal that closed while WebGL loaded alone', async () => {
    pretendPlatform('windows');
    const { terminal, loadAddon } = fakeTerminal();
    const refit = vi.fn();

    syncRenderer(terminal, false, () => false, refit);
    await vi.dynamicImportSettled();

    expect(loadAddon).not.toHaveBeenCalled();
    expect(refit).not.toHaveBeenCalled();
  });

  it('draws a see-through terminal with the DOM renderer, and goes back to WebGL after', async () => {
    pretendPlatform('windows');
    dispose.mockClear();
    const { terminal, loadAddon } = fakeTerminal();
    const refit = vi.fn();

    syncRenderer(terminal, true, () => true, refit);
    await vi.dynamicImportSettled();
    expect(loadAddon).not.toHaveBeenCalled();

    syncRenderer(terminal, false, () => true, refit);
    await vi.waitFor(() => expect(loadAddon).toHaveBeenCalledOnce());

    syncRenderer(terminal, true, () => true, refit);
    expect(dispose).toHaveBeenCalledOnce();
    expect(refit).toHaveBeenCalledTimes(2);
  });

  it('does not attach WebGL that arrives after the terminal went see-through', async () => {
    pretendPlatform('windows');
    const { terminal, loadAddon } = fakeTerminal();

    syncRenderer(terminal, false, () => true, vi.fn());
    syncRenderer(terminal, true, () => true, vi.fn());
    await vi.dynamicImportSettled();

    expect(loadAddon).not.toHaveBeenCalled();
  });

  it('stays on the DOM renderer once WebGL lost its context, through any later change', async () => {
    pretendPlatform('windows');
    dispose.mockClear();
    const { terminal, loadAddon } = fakeTerminal();
    const refit = vi.fn();

    syncRenderer(terminal, false, () => true, refit);
    await vi.waitFor(() => expect(loadAddon).toHaveBeenCalledOnce());
    contextLoss.handler?.();
    expect(dispose).toHaveBeenCalledOnce();

    // The wallpaper's dim slider, a theme: each sends the terminal's look again.
    for (const isSeeThrough of [false, true, false, false]) {
      syncRenderer(terminal, isSeeThrough, () => true, refit);
    }
    await vi.dynamicImportSettled();
    expect(loadAddon).toHaveBeenCalledOnce();
  });
});
