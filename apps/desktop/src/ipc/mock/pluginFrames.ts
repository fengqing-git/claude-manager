import type { ParamsOf } from '../methods';
import type { InstalledPlugin, InstalledPlugins } from '../types';
import type { MockRuntime } from './runtime';

// Sample plugins with pages, for previewing plugin frames in the browser with `?pluginFrames`.
// Without the flag nothing is added: the store's own mocks answer for plugins.

const NOW = '2026-12-01T09:00:00Z';

function samplePlugin(
  patch: Partial<InstalledPlugin> & Pick<InstalledPlugin, 'id' | 'slug' | 'name'>,
): InstalledPlugin {
  return {
    version: '1.0.0',
    build: 1,
    kind: 'app',
    native: false,
    tier: 'regular',
    publisher: 'Sample Studio',
    enabled: true,
    state: 'running',
    blocked: null,
    accounts: [],
    folders: [],
    abilities: { sees: [], does: [], connects: [] },
    placements: [],
    update: null,
    maintenance: false,
    installedAt: NOW,
    updatedAt: NOW,
    ...patch,
  };
}

/** The plugins the preview lists; their slugs pick the sample pages (`plugins/frame/preview`). */
export function previewPlugins(): InstalledPlugin[] {
  return [
    samplePlugin({
      id: '0b6f9c1e-5c1a-4d6e-9a43-2f7d1f0c9a01',
      slug: 'sample-weather',
      name: 'Weather',
      placements: [
        { id: 'forecast', place: 'sidebar', entry: 'ui/index.html', title: 'Weather' },
        { id: 'prefs', place: 'settings', entry: 'ui/settings.html', title: 'Weather' },
        { id: 'today', place: 'toolbar', entry: 'ui/today.html', title: 'Today' },
        { id: 'radar', place: 'crewPanel', entry: 'ui/radar.html', title: 'Radar' },
        { id: 'board', place: 'window', entry: 'ui/board.html', title: 'Weather board' },
      ],
    }),
    samplePlugin({
      id: '0b6f9c1e-5c1a-4d6e-9a43-2f7d1f0c9a02',
      slug: 'sample-hostile',
      name: 'Hostile sample',
      placements: [{ id: 'attacks', place: 'sidebar', entry: 'ui/index.html', title: 'Attacks' }],
    }),
    samplePlugin({
      id: '0b6f9c1e-5c1a-4d6e-9a43-2f7d1f0c9a03',
      slug: 'sample-blocked',
      // Someone else's words: marks stacked on every letter, and markup that must stay text.
      name: 'Z̴̡̛͓̟̺̫̖̙̤̗̲̙̓̾̅̎̂͗̀͛͒̓͝a̷̡̧̛̹̮̦͎̘̻̐̈́̇̈́̏͗͗̈́͘̚͝ͅl̸̢̛̛̟̳̖͍̭̥̎̊̿̓̎̓̐̓͜͝g̶̨̨̘̗̤͍̙̹̫̋̓̀̉̽͂̋̅͘͝o̵̧̢̹̯͖̪̫̺͂̃̍̀̊̓̊̕͠',
      blocked: {
        action: 'disable',
        reason: 'Sent account data to an undeclared server. <img src=x onerror=alert(1)>',
      },
      placements: [{ id: 'main', place: 'sidebar', entry: 'ui/index.html', title: 'Blocked page' }],
    }),
    samplePlugin({
      id: '0b6f9c1e-5c1a-4d6e-9a43-2f7d1f0c9a04',
      slug: 'sample-crashed',
      name: 'Crashed sample',
      state: 'failed',
      placements: [{ id: 'main', place: 'sidebar', entry: 'ui/index.html', title: 'Crashed page' }],
    }),
  ];
}

export function pluginFramesPreviewed(): boolean {
  return (
    typeof window !== 'undefined' && new URLSearchParams(window.location.search).has('pluginFrames')
  );
}

/** A tiny square icon as a data URL, shown through `<img>` only. */
const ICON =
  'data:image/svg+xml;base64,' +
  btoa(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="8" fill="#0a84ff"/><circle cx="16" cy="16" r="7" fill="#fff"/></svg>',
  );

export function pluginFrameHandlers(runtime: MockRuntime) {
  if (!pluginFramesPreviewed()) return {};
  const list: InstalledPlugins = { plugins: previewPlugins(), removed: [], autoUpdate: true };
  return {
    'plugin.list': async () => structuredClone(list),
    'plugin.icon': async () => ({ dataUrl: ICON }),
    // The sample plugin answers each message, echoing whose page the app said it came from.
    'plugin.uiCall': async ({ plugin, page, json }: ParamsOf<'plugin.uiCall'>) => {
      runtime.schedule(150, () =>
        runtime.emit({
          event: 'plugin.uiMessage',
          data: {
            plugin,
            page,
            json: JSON.stringify({ received: json.length, plugin, page }),
          },
        }),
      );
      return null;
    },
  };
}
