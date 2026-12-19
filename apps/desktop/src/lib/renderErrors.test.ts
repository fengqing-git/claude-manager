import { error as logError } from '@tauri-apps/plugin-log';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { detectHost } from './platform';
import { componentStackOf, errorDetail, renderErrorOptions } from './renderErrors';

vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn(async () => {}) }));
vi.mock('./platform', async (original) => ({
  ...(await original<typeof import('./platform')>()),
  detectHost: vi.fn(() => 'tauri'),
}));

const STACK = '\n    at Broken (index.js:1:1)\n    at Sidebar (index.js:2:2)';
const written = () => vi.mocked(logError).mock.calls.map(([entry]) => entry);

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(logError).mockClear();
  vi.mocked(detectHost).mockReturnValue('tauri');
  vi.spyOn(console, 'error').mockImplementation(() => {});
  window.location.hash = '#/team?project=/Users/someone/project';
});

afterEach(() => {
  vi.useRealTimers();
  window.location.hash = '';
});

describe('errors React catches while it renders', () => {
  it('go to gui.log with the components they came from and the route, without its query', () => {
    const error = new Error('Minified React error #185');
    renderErrorOptions({ toGuiLog: true }).onCaughtError?.(error, { componentStack: STACK });
    const [entry] = written();
    expect(entry).toMatch(/^render error \(caught\) at \/team: Error: Minified React error #185\n/);
    expect(entry).toContain('components:\n    at Broken (index.js:1:1)\n    at Sidebar');
    expect(entry).not.toContain('someone');
    expect(componentStackOf(error)).toBe(STACK.slice(1));
    expect(console.error).toHaveBeenCalledWith(error);
  });

  it('are written once in ten seconds when the same one comes again and again', () => {
    const { onCaughtError, onUncaughtError } = renderErrorOptions({ toGuiLog: true });
    // Thrown anew each time from the same place, as a render loop does.
    const again = () =>
      Object.assign(new Error('the same loop'), {
        stack: 'Error: the same loop\n    at Loop (a.js:9:9)',
      });
    for (let time = 0; time < 50; time += 1) onCaughtError?.(again(), { componentStack: STACK });
    onUncaughtError?.(again(), { componentStack: STACK });
    expect(written()).toHaveLength(1);
    onCaughtError?.(new Error('another'), { componentStack: STACK });
    expect(written()).toHaveLength(2);
    vi.advanceTimersByTime(10_000);
    onUncaughtError?.(again(), {});
    expect(written()).toHaveLength(3);
    expect(written()[2]).toMatch(/^render error \(uncaught\) .*\ncomponents:\nunknown$/s);
  });

  it('are cut to 4000 characters', () => {
    renderErrorOptions({ toGuiLog: true }).onCaughtError?.(new Error('x'.repeat(9000)), {
      componentStack: STACK,
    });
    expect(written()[0]).toHaveLength(4000);
  });

  it('keep the components they came from when a long stack would fill the entry', () => {
    // A render loop's stack on a Mac: a hundred frames, far past what an entry holds.
    const frames = (name: string) =>
      Array.from(
        { length: 100 },
        (_, frame) => `${name}@tauri://localhost/assets/index-BxQ3vY1p.js:2:${10_000 + frame}`,
      ).join('\n');
    const loop = Object.assign(new Error('Minified React error #185'), {
      stack: frames('forceStoreRerender'),
    });
    renderErrorOptions({ toGuiLog: true }).onCaughtError?.(loop, { componentStack: STACK });
    const [entry = ''] = written();
    expect(entry.length).toBeLessThanOrEqual(4000);
    expect(entry).toMatch(/^render error \(caught\) at \/team: Error: Minified React error #185\n/);
    expect(entry).toMatch(/…\ncomponents:\n {4}at Broken \(index\.js:1:1\)\n {4}at Sidebar/);
    // Components that run long too leave the start of the stack its room.
    const deep = Object.assign(new Error('a deeper loop'), { stack: frames('dispatchSetState') });
    const many = `${STACK}${'\n    at Wrap (index.js:3:3)'.repeat(200)}`;
    renderErrorOptions({ toGuiLog: true }).onCaughtError?.(deep, { componentStack: many });
    const longer = written()[1] ?? '';
    expect(longer).toHaveLength(4000);
    expect(longer.indexOf('\ncomponents:\n    at Broken')).toBeGreaterThan(1500);
  });

  it('stay in the console in the other windows, and outside the desktop app', () => {
    const error = new Error('in a plugin window');
    renderErrorOptions({ toGuiLog: false }).onCaughtError?.(error, { componentStack: STACK });
    vi.mocked(detectHost).mockReturnValue('browser');
    renderErrorOptions({ toGuiLog: true }).onCaughtError?.(new Error('in the browser'), {
      componentStack: STACK,
    });
    expect(logError).not.toHaveBeenCalled();
    expect(console.error).toHaveBeenCalledTimes(2);
    // The error page can still say where it came from.
    expect(componentStackOf(error)).toBe(STACK.slice(1));
  });
});

describe('what an error says', () => {
  it('starts with its message, which a stack from WebKit leaves out', () => {
    const fromWebKit = new TypeError('x is undefined');
    fromWebKit.stack = 'Sidebar@tauri://localhost/assets/index.js:1:2';
    expect(errorDetail(fromWebKit)).toBe(
      'TypeError: x is undefined\nSidebar@tauri://localhost/assets/index.js:1:2',
    );
    const fromChromium = new Error('boom');
    fromChromium.stack = 'Error: boom\n    at Sidebar (index.js:1:2)';
    expect(errorDetail(fromChromium)).toBe(fromChromium.stack);
    expect(errorDetail('thrown as text')).toBe('thrown as text');
  });
});
