import { expect, it } from 'vitest';

// The app's side of plugin pages never turns text into markup: whatever a plugin or the store
// says is shown as text, and the plugin's own pages stay in their frames.

const sources = import.meta.glob<string>(
  ['./**/*.ts', './**/*.tsx', '!./**/*.test.ts', '!./**/*.test.tsx'],
  {
    query: '?raw',
    import: 'default',
    eager: true,
  },
);

const COMMANDS = [
  'plugin_frame_url',
  'plugin_window_open',
  'plugin_window_feed',
  'plugin_window_call',
  'plugin_window_ready',
  'plugin_window_drag',
  'plugin_window_close',
  'plugin_window_end_grant',
];

it('never writes markup from text, nor reaches the shell beyond the plugin commands', () => {
  const files = Object.entries(sources);
  expect(files.length).toBeGreaterThan(10);
  for (const [name, text] of files) {
    // The preview's sample pages are markup by nature, and live only in development.
    if (name === './preview.ts') continue;
    for (const sink of [
      'dangerouslySetInnerHTML',
      '.innerHTML',
      '.outerHTML',
      'insertAdjacentHTML',
      'document.write',
      'createContextualFragment',
      'srcdoc',
    ]) {
      expect(text.includes(sink), `${name} uses ${sink}`).toBe(false);
    }
    for (const match of text.matchAll(/(?:invoke|command)<[^>]*>\('([a-z_]+)'/g)) {
      expect(COMMANDS, `${name} calls ${match[1]}`).toContain(match[1]);
    }
  }
});

it('frames every plugin page in the one sandbox, delegating nothing', () => {
  const frame = sources['./PluginFrame.tsx'] ?? '';
  expect(frame).toContain("FRAME_SANDBOX = 'allow-scripts'");
  expect(frame).toContain('sandbox={FRAME_SANDBOX}');
  expect(frame).toContain('allow=""');
  expect(frame).toContain('referrerPolicy="no-referrer"');
  expect(frame.match(/<iframe/g)).toHaveLength(1);
  const framed = Object.entries(sources).filter(([, text]) => text.includes('<iframe'));
  expect(framed.map(([name]) => name)).toEqual(['./PluginFrame.tsx']);
});
