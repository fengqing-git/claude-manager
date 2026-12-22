import './desktop.css';
import './sound/soundButton.css';
import { detectHost } from '@/lib/platform';
import { startDesktopWindow } from './desktopWindow';
import { createTauriHost, type DesktopHost } from './host';

// One Linux window of Claude Desktop: its pixels fill this page, which has nothing of its own.

const canvas = document.getElementById('screen');
const field = document.getElementById('field');
const titleBar = document.getElementById('title-bar') ?? undefined;
const session = document.getElementById('session') ?? undefined;
const muteButton = document.getElementById('mute');
const mute = muteButton instanceof HTMLButtonElement ? muteButton : undefined;
if (!(canvas instanceof HTMLCanvasElement) || !(field instanceof HTMLTextAreaElement)) {
  throw new Error('desktop.html is missing its canvas or text field');
}

/** The pixels have no text of their own; they are named after the window, as the system is. */
function nameAfterWindow(host: DesktopHost, elements: HTMLElement[]): void {
  const apply = () => {
    for (const element of elements) element.setAttribute('aria-label', document.title);
  };
  const refresh = () => {
    void host.title().then((title) => {
      if (title && title !== document.title) document.title = title;
    });
  };
  const titleElement = document.querySelector('title');
  if (titleElement) new MutationObserver(apply).observe(titleElement, { childList: true });
  window.addEventListener('focus', refresh);
  apply();
  refresh();
}

function run(host: DesktopHost): void {
  if (!(canvas instanceof HTMLCanvasElement) || !(field instanceof HTMLTextAreaElement)) return;
  nameAfterWindow(host, [canvas, field]);
  startDesktopWindow({ host, canvas, field, titleBar, session, mute }).catch((error: unknown) => {
    console.error('desktop window: could not attach to the shell', error);
  });
}

if (detectHost() === 'tauri') {
  run(createTauriHost());
} else if (import.meta.env.DEV && new URLSearchParams(window.location.search).has('harness')) {
  void import('./harness/harness').then(({ startHarness }) =>
    startHarness({ canvas, field, titleBar, session, mute }),
  );
}
