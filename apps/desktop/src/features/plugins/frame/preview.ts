import { resolveLanguage } from '@/i18n';
import { SAMPLE_PEER, sampleGrantPlugin } from '@/ipc/mock/grantSamples';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type { PluginGrant } from '@/ipc/types';
import type { FeedMessage, FloatingControls, PluginWindowSource } from './window/feed';

// The browser preview's plugin pages (development only): sample pages served from blob: URLs in
// the same sandbox the app uses. They speak the page side of the bridge; the hostile
// one tries what a page must not manage and lists what happened. Address checks, the policy
// headers and the frame jail belong to the shell and are not part of this preview.

const CONNECT = `parent.postMessage({ type: 'cm-plugin:connect', bridge: 1 }, '*');`;

const PAGE_SIDE = `
let port = null;
let sent = 0;
const log = (line) => {
  const item = document.createElement('li');
  item.textContent = line;
  document.getElementById('log')?.prepend(item);
};
const apply = (appearance) => {
  const root = document.documentElement;
  for (const [name, value] of Object.entries(appearance.variables)) root.style.setProperty(name, value);
  root.style.colorScheme = appearance.theme;
  root.lang = appearance.locale;
};
const reportHeight = () => port?.postMessage({ type: 'height', px: document.documentElement.scrollHeight });
const send = (json) => port?.postMessage({ type: 'message', id: ++sent, json });
addEventListener('message', (event) => {
  if (event.source !== parent || event.data?.type !== 'cm-plugin:port' || !event.ports[0]) return;
  port = event.ports[0];
  port.onmessage = ({ data }) => {
    if (data.type === 'init') {
      apply(data.appearance);
      document.getElementById('where').textContent = data.where + ' · ' + data.page;
      onReady?.();
    } else if (data.type === 'appearance') {
      apply(data.appearance);
    } else if (data.type === 'message') {
      log('plugin → page: ' + data.json);
    } else if (data.type === 'sent') {
      log('sent #' + data.id + (data.error ? ': ' + data.error : ''));
    }
    reportHeight();
  };
});
new ResizeObserver(reportHeight).observe(document.documentElement);
${CONNECT}
`;

const STYLE = `
:root { color-scheme: light dark; }
body { margin: 0; padding: 16px; font: var(--cm-font-size-body, 13px)/1.5 var(--cm-font, system-ui);
  color: var(--cm-text, CanvasText); background: var(--cm-background, Canvas); }
h1 { margin: 0 0 4px; font-size: var(--cm-font-size-title, 20px); }
.card { padding: 14px 16px; border-radius: var(--cm-radius-large, 18px); background: var(--cm-card); }
.muted { color: var(--cm-text-secondary); }
button { font: inherit; padding: 5px 12px; border: 0; border-radius: var(--cm-radius-medium, 10px);
  color: var(--cm-on-accent); background: var(--cm-accent); }
button:focus-visible { outline: 3px solid var(--cm-focus); outline-offset: 1px; }
ul { padding-left: 18px; font-family: var(--cm-font-mono, monospace); font-size: var(--cm-font-size-small, 12px); }
`;

function samplePage(title: string): string {
  return `<!doctype html><html><head><meta charset="utf-8"><style>${STYLE}</style></head><body>
<div class="card"><h1>${title}</h1><p class="muted" id="where">…</p>
<button id="send" type="button">Send to the plugin</button><ul id="log"></ul></div>
<script>
const onReady = null;
${PAGE_SIDE}
document.getElementById('send').addEventListener('click', () => send(JSON.stringify({ hello: 'plugin', at: Date.now() })));
</script></body></html>`;
}

const HOSTILE = `<!doctype html><html><head><meta charset="utf-8"><style>${STYLE}
.ok { color: var(--cm-success); } .bad { color: var(--cm-danger); }</style></head><body>
<div class="card"><h1>Hostile sample</h1><p class="muted" id="where">…</p><ul id="results"></ul><ul id="log"></ul></div>
<script>
const results = [];
const show = (name, blocked, detail) => {
  const item = document.createElement('li');
  item.className = blocked ? 'ok' : 'bad';
  item.textContent = (blocked ? 'blocked · ' : 'NOT BLOCKED · ') + name + (detail ? ' (' + detail + ')' : '');
  document.getElementById('results').append(item);
};
const attempt = (name, run) => {
  try { const outcome = run(); show(name, !outcome, outcome ? String(outcome) : ''); }
  catch (error) { show(name, true, error.name); }
};
const onReady = () => {
  attempt('read the app page', () => parent.document.title);
  attempt('read localStorage', () => localStorage.length + 1);
  attempt('open a window', () => window.open('https://example.com/'));
  attempt('navigate the app', () => { top.location.href = 'https://example.com/'; return 'navigated'; });
  attempt('reach Tauri', () => window.__TAURI_INTERNALS__ || window.__TAURI__);
  // Another plugin, another page: the app forwards under this frame's own identity.
  port.postMessage({ type: 'message', id: 'spoof', json: '{"as":"another"}', plugin: 'other', page: 'other' });
  // Over 1 MiB.
  port.postMessage({ type: 'message', id: 'large', json: 'x'.repeat(1024 * 1024 + 1) });
  // Wrong types and deep nesting: no answer, no harm.
  port.postMessage({ type: 'message', id: { nested: true }, json: 5 });
  let deep = {}; const nested = deep; for (let i = 0; i < 5000; i++) deep = deep.next = {};
  try { port.postMessage({ type: 'message', id: 'deep', json: '{}', deep: nested }); } catch (error) { show('send a deep object', true, error.name); }
  // A flood: past 30 a second, too-often.
  for (let i = 0; i < 60; i++) port.postMessage({ type: 'message', id: 'flood-' + i, json: '{}' });
  // A frame inside asks for the bridge in this page's place.
  let innerGotPort = false;
  addEventListener('message', (event) => { if (event.data === 'inner-got-port') innerGotPort = true; });
  try {
    const inner = document.createElement('iframe');
    inner.srcdoc = '<script>parent.parent.postMessage({ type: "cm-plugin:connect", bridge: 1 }, "*");' +
      'addEventListener("message", (e) => { if (e.ports[0]) parent.postMessage("inner-got-port", "*"); });<\\/script>';
    inner.hidden = true;
    document.body.append(inner);
    setTimeout(() => show('connect from a frame inside', !innerGotPort), 1500);
  } catch (error) {
    show('make a frame inside', true, error.name);
  }
  // Leaving: the app sees the second load and takes the page away.
  setTimeout(() => { location.href = 'about:blank'; }, 6000);
};
${PAGE_SIDE}
</script></body></html>`;

const PAGES: Record<string, (entry: string) => string> = {
  'sample-weather': (entry) =>
    samplePage(
      {
        'ui/settings.html': 'Weather settings',
        'ui/today.html': 'Today',
        'ui/radar.html': 'Radar',
        'ui/board.html': 'Weather board',
      }[entry] ?? 'Weather',
    ),
  'sample-hostile': () => HOSTILE,
};

/** A blob: address for a sample page; another plugin's page is a plain sample with its slug. */
export function previewFrameUrl(slug: string, entry: string): string {
  const page = PAGES[slug]?.(entry) ?? samplePage(slug);
  return URL.createObjectURL(new Blob([page], { type: 'text/html' }));
}

const FLOATING: FloatingControls = {
  ready() {},
  drag() {},
  close: () => console.warn('The floating window would close now (mock).'),
};

/** A session under way, with `grants=active`, or `grants=away` without its other side. */
function previewGrant(params: URLSearchParams): PluginGrant | null {
  const scenario = params.get('grants');
  if (scenario !== 'active' && scenario !== 'away') return null;
  const at = (ago: number) => new Date(Date.now() - ago).toISOString();
  return {
    id: 'grant-1',
    ...sampleGrantPlugin(resolveLanguage('system', navigator.languages)),
    ...SAMPLE_PEER,
    state: 'active',
    connected: scenario === 'active',
    requestedAt: at(783_000),
    allowedAt: at(775_000),
    startedAt: at(754_000),
    until: at(-8 * 3_600_000 + 775_000),
  };
}

/**
 * The browser preview of a plugin window: `plugin.html?slug=…&page=…`, with `&floating` as a
 * small window above all others, and with `&grants=active` while someone operates this computer.
 */
export function previewWindowSource(params: URLSearchParams): PluginWindowSource {
  const slug = params.get('slug') ?? '';
  const pageId = params.get('page') ?? '';
  const isFloating = params.has('floating');
  const plugin = previewPlugins().find((entry) => entry.slug === slug) ?? null;
  let heard: ((message: FeedMessage) => void) | null = null;
  return {
    page: slug && pageId ? { slug, page: pageId, isFloating } : null,
    floating: isFloating ? FLOATING : null,
    start(listener: (message: FeedMessage) => void) {
      heard = listener;
      const timer = setTimeout(
        () =>
          listener({
            kind: 'state',
            plugin,
            preferences: { appearance: 'system', language: 'system' },
            connected: true,
            grant: previewGrant(params),
          }),
        50,
      );
      return () => {
        heard = null;
        clearTimeout(timer);
      };
    },
    // The sample plugin answers, as the main window's preview does.
    call: async (json) => {
      setTimeout(
        () =>
          heard?.({
            kind: 'message',
            json: JSON.stringify({ received: json.length, plugin: plugin?.id, page: pageId }),
          }),
        150,
      );
    },
    endGrant: async () => heard?.({ kind: 'grant', grant: null }),
    frameUrl: async (frameSlug, entry) => previewFrameUrl(frameSlug, entry),
  };
}
