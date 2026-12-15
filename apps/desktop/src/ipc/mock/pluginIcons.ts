// Sample plugin icons as the daemon hands them out: square pictures as `data:` URLs.

interface Look {
  /** Light, base and dark tones of the tile, or a white tile with the glyph in `ink`. */
  tones?: readonly [string, string, string];
  ink?: string;
  /** Lucide glyph paths, on a 24-unit grid. */
  glyph: readonly string[];
}

const LOOKS: Record<string, Look> = {
  'proxy-health': {
    tones: ['#64a5f6', '#1f7cf2', '#1a62bf'],
    glyph: [
      'M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2',
    ],
  },
  'chat-export': {
    ink: '#c96f15',
    glyph: [
      'M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z',
      'M14 2v4a2 2 0 0 0 2 2h4',
      'M12 18v-6',
      'm9 15 3 3 3-3',
    ],
  },
  'quota-radar': {
    tones: ['#5ebfc5', '#1a9fa8', '#157d85'],
    glyph: [
      'M19.07 4.93A10 10 0 0 0 6.99 3.34',
      'M4 6h.01',
      'M2.29 9.62A10 10 0 1 0 21.31 8.35',
      'M16.24 7.76A6 6 0 1 0 8.23 16.67',
      'M12 18h.01',
      'M17.99 11.66A6 6 0 0 1 15.77 16.67',
      'M14 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0',
      'm13.41 10.59 5.66-5.66',
    ],
  },
  'prompt-snippets': {
    tones: ['#e983b1', '#e0508f', '#b44072'],
    glyph: ['M17 5H3', 'M21 12H8', 'M21 19H8', 'M3 12v7'],
  },
  'translate-polish': {
    ink: '#7a49c0',
    glyph: ['m5 8 6 6', 'm4 14 6-6 2-3', 'M2 5h12', 'M7 2h1', 'm22 22-5-10-5 10', 'M14 18h6'],
  },
  'weather-helper': {
    tones: ['#f0b24f', '#e9821c', '#bb6816'],
    glyph: [
      'M12 2v2',
      'm4.93 4.93 1.41 1.41',
      'M20 12h2',
      'm19.07 4.93-1.41 1.41',
      'M15.947 12.65a4 4 0 0 0-5.925-4.128',
      'M13 22H7a5 5 0 1 1 4.9-6H13a3 3 0 0 1 0 6Z',
    ],
  },
  'clipboard-sync': {
    tones: ['#9aa0ab', '#6b7280', '#565c67'],
    glyph: [
      'M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1Z',
      'M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2',
    ],
  },
  'focus-timer': {
    tones: ['#6fc485', '#2aa84a', '#22863b'],
    glyph: ['M10 2h4', 'M12 14l3-3', 'M20 14a8 8 0 1 1-16 0 8 8 0 0 1 16 0'],
  },
};

/** The sample's icon for `slug`, or none when the plugin ships without one. */
export function pluginIcon(slug: string): string | null {
  const look = LOOKS[slug];
  if (!look) return null;
  const tile = look.tones
    ? `<linearGradient id="g" x1="0.15" y1="0" x2="0.45" y2="1"><stop offset="0" stop-color="${look.tones[0]}"/><stop offset=".52" stop-color="${look.tones[1]}"/><stop offset="1" stop-color="${look.tones[2]}"/></linearGradient>`
    : '<linearGradient id="g" x1="0" y1="0" x2="0.2" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#eef0f4"/></linearGradient>';
  const ink = look.ink ?? '#ffffff';
  const paths = look.glyph.map((path) => `<path d="${path}"/>`).join('');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs>${tile}</defs><rect width="64" height="64" fill="url(#g)"/><g transform="translate(15.4 15.4) scale(1.39)" fill="none" stroke="${ink}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">${paths}</g></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}
