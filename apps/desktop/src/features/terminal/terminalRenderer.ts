import type { Terminal } from '@xterm/xterm';
import { isMac } from '@/lib/platform';

type WebglModule = typeof import('@xterm/addon-webgl');
type WebglAddon = InstanceType<WebglModule['WebglAddon']>;

/**
 * Whether terminals draw with xterm's WebGL renderer. On macOS, WebKit rasterizes WebGL glyphs
 * with regular text as heavy as bold and blurs xterm's drawn box lines, while its own text
 * rendering matches Terminal.app; it keeps up with heavy output there too. WebView2 on Windows
 * keeps the faster WebGL renderer.
 */
export function drawsWithWebgl(): boolean {
  return !isMac();
}

let webglModule: Promise<WebglModule | null> | null = null;

function loadWebgl(): Promise<WebglModule | null> {
  webglModule ??= import('@xterm/addon-webgl').catch(() => null);
  return webglModule;
}

// The WebGL renderer is a large module of its own. Where it is used, it starts loading with the
// registry, so it is ready by the time a terminal opens; until then xterm draws with its DOM
// renderer.
if (drawsWithWebgl()) void loadWebgl();

/** Each terminal's WebGL renderer, while it draws with one. */
const renderers = new WeakMap<Terminal, WebglAddon>();
/** What each terminal was last asked for, so a late module load follows the latest wish. */
const wishes = new WeakMap<Terminal, boolean>();
/**
 * Terminals whose WebGL context was lost. They stay on the DOM renderer: a new context on every
 * change of look (the wallpaper's dim slider sends many) would only be lost again.
 */
const lostContexts = new WeakSet<Terminal>();

/**
 * Puts `terminal` on the renderer it should draw with now. A see-through terminal (over a
 * wallpaper) keeps the DOM renderer everywhere: WebGL paints every dim or italic cell's
 * background solid, which shows as boxes once the background is transparent. `isCurrent` says
 * whether the terminal is still open once the module has loaded; `refit` runs after a switch,
 * since cells measure slightly differently in WebGL.
 */
export function syncRenderer(
  terminal: Terminal,
  isSeeThrough: boolean,
  isCurrent: () => boolean,
  refit: () => void,
) {
  const wantsWebgl = drawsWithWebgl() && !isSeeThrough && !lostContexts.has(terminal);
  wishes.set(terminal, wantsWebgl);
  const current = renderers.get(terminal);
  if (!wantsWebgl) {
    if (!current) return;
    renderers.delete(terminal);
    current.dispose();
    refit();
    return;
  }
  if (current) return;
  void loadWebgl().then((module) => {
    if (!module || !isCurrent() || !wishes.get(terminal) || renderers.has(terminal)) return;
    try {
      const webgl = new module.WebglAddon();
      webgl.onContextLoss(() => {
        lostContexts.add(terminal);
        renderers.delete(terminal);
        webgl.dispose();
      });
      terminal.loadAddon(webgl);
      renderers.set(terminal, webgl);
      refit();
    } catch {
      // No WebGL here; xterm keeps its DOM renderer.
    }
  });
}
