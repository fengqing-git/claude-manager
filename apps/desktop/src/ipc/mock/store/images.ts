// Stand-in pictures for the sample store: full-bleed square icons, as developers hand them in,
// and screenshots of a made-up window, both as SVG data the way the background service passes
// real ones on.

export type Hue = 'blue' | 'purple' | 'pink' | 'orange' | 'yellow' | 'green' | 'teal' | 'graphite';

const HUES: Record<Hue, string> = {
  blue: '#1f7cf2',
  purple: '#8a55d6',
  pink: '#e0508f',
  orange: '#e9821c',
  yellow: '#c99a06',
  green: '#2aa84a',
  teal: '#1a9fa8',
  graphite: '#6b7280',
};

/** Simple line drawings on a 24-unit grid. */
const GLYPHS = {
  radar:
    '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="5"/><path d="M12 12l6.4-6.4"/><circle cx="12" cy="12" r="1.2" fill="currentColor"/>',
  bell: '<path d="M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15z"/><path d="M10 20.5a2 2 0 0 0 4 0"/>',
  timer: '<circle cx="12" cy="13.5" r="7.5"/><path d="M12 13.5V9.5M9.5 3h5"/>',
  bubble:
    '<path d="M5 5.5h14a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-7.5L7 20.5V17H5a2 2 0 0 1-2-2V7.5a2 2 0 0 1 2-2z"/><path d="M8 10h8M8 13h5"/>',
  export: '<path d="M7 3h7l4 4v14H7z"/><path d="M14 3v4h4M12 10.5v6.5M9.2 14.2 12 17l2.8-2.8"/>',
  plug: '<path d="M9 3v5M15 3v5M6.5 8h11v3.5a5.5 5.5 0 0 1-11 0z"/><path d="M12 17v4"/>',
  commit: '<circle cx="12" cy="12" r="3.2"/><path d="M3 12h5.8M15.2 12H21"/>',
  globe:
    '<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="3.8" ry="9"/><path d="M3.5 9h17M3.5 15h17"/>',
  pulse: '<path d="M3 12h4l2.6-6.5 4.8 13 2.6-6.5h4"/>',
  checklist: '<path d="m4 7 2 2 3.5-3.5M4 15.5l2 2 3.5-3.5M12.5 7.5H20M12.5 16H20"/>',
  chart: '<path d="M3.5 20.5h17M6 20.5V12M12 20.5V5.5M18 20.5V14"/>',
  daynight:
    '<circle cx="12" cy="12" r="7.5"/><path d="M12 4.5a7.5 7.5 0 0 0 0 15z" fill="currentColor"/>',
  key: '<circle cx="8" cy="15.5" r="4.5"/><path d="m11.2 12.3 8.3-8.3M16.5 7l2.5 2.5"/>',
  shield:
    '<path d="M12 3 19 6v5.5c0 4.5-3 7.8-7 9.5-4-1.7-7-5-7-9.5V6z"/><path d="m9 12 2.2 2.2L15.5 10"/>',
  terminal:
    '<rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="m7 9.5 3 2.5-3 2.5M12 15h5"/>',
  database:
    '<ellipse cx="12" cy="6" rx="7.5" ry="3"/><path d="M4.5 6v12c0 1.7 3.4 3 7.5 3s7.5-1.3 7.5-3V6M4.5 12c0 1.7 3.4 3 7.5 3s7.5-1.3 7.5-3"/>',
  palette:
    '<path d="M12 3a9 9 0 1 0 0 18c1.4 0 2-1 1.6-2.2-.5-1.3.3-2.8 1.8-2.8H18a3 3 0 0 0 3-3c0-5.5-4-10-9-10z"/><circle cx="7.5" cy="11" r="1.2" fill="currentColor"/><circle cx="10.5" cy="7" r="1.2" fill="currentColor"/><circle cx="15.5" cy="7.5" r="1.2" fill="currentColor"/>',
  people:
    '<circle cx="9" cy="8.5" r="3.5"/><path d="M2.5 20a6.5 6.5 0 0 1 13 0"/><path d="M16 5.2a3.5 3.5 0 0 1 0 6.6M18.5 14.5a6.5 6.5 0 0 1 3 5.5"/>',
  bolt: '<path d="M13 2.5 4.5 13.5H11l-1 8 8.5-11H12z"/>',
  cloud: '<path d="M7 18.5h10.5a4 4 0 0 0 .5-8 6 6 0 0 0-11.6 1.4A3.4 3.4 0 0 0 7 18.5z"/>',
  calendar:
    '<rect x="3.5" y="5" width="17" height="15.5" rx="2.5"/><path d="M3.5 10h17M8 3v4M16 3v4"/>',
  link: '<path d="M10 14a4.5 4.5 0 0 0 6.4 0l3-3a4.5 4.5 0 0 0-6.4-6.4l-1.2 1.2"/><path d="M14 10a4.5 4.5 0 0 0-6.4 0l-3 3a4.5 4.5 0 0 0 6.4 6.4l1.2-1.2"/>',
  sparkle:
    '<path d="M12 3c.6 4.2 2.8 6.4 7 7-4.2.6-6.4 2.8-7 7-.6-4.2-2.8-6.4-7-7 4.2-.6 6.4-2.8 7-7z"/><path d="M19 15.5c.3 1.6 1 2.3 2.5 2.5-1.5.2-2.2.9-2.5 2.5-.3-1.6-1-2.3-2.5-2.5 1.5-.2 2.2-.9 2.5-2.5z"/>',
  folder:
    '<path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
  route:
    '<circle cx="6" cy="18" r="2.5"/><circle cx="18" cy="6" r="2.5"/><path d="M8.5 18H15a3.5 3.5 0 0 0 0-7H9a3.5 3.5 0 0 1 0-7h6.5"/>',
} as const;

export type Glyph = keyof typeof GLYPHS;

function channel(hex: string, at: number): number {
  return Number.parseInt(hex.slice(at, at + 2), 16);
}

/** `hex` moved toward `toward` (0 black … 255 white) by `share`. */
function mix(hex: string, toward: number, share: number): string {
  const parts = [1, 3, 5].map((at) => {
    const value = Math.round(channel(hex, at) * (1 - share) + toward * share);
    return value.toString(16).padStart(2, '0');
  });
  return `#${parts.join('')}`;
}

function dataUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

export function iconSvg(hue: Hue, glyph: Glyph, light = false): string {
  const base = HUES[hue];
  const ink = light ? mix(base, 0, 0.08) : '#ffffff';
  const fill = light
    ? '<linearGradient id="g" x1="0.2" y1="0" x2="0.6" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#eef0f4"/></linearGradient>'
    : `<linearGradient id="g" x1="0.25" y1="0" x2="0.75" y2="1"><stop offset="0" stop-color="${mix(base, 255, 0.22)}"/><stop offset="0.52" stop-color="${base}"/><stop offset="1" stop-color="${mix(base, 0, 0.22)}"/></linearGradient>`;
  const shine = light
    ? ''
    : '<radialGradient id="s" cx="0.2" cy="0" r="0.75"><stop offset="0" stop-color="#ffffff" stop-opacity="0.34"/><stop offset="0.55" stop-color="#ffffff" stop-opacity="0"/></radialGradient><rect width="128" height="128" fill="url(#s)"/>';
  return dataUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128"><defs>${fill}</defs><rect width="128" height="128" fill="url(#g)"/>${shine.replace('<radialGradient', '<defs><radialGradient').replace('</radialGradient>', '</radialGradient></defs>')}<g transform="translate(30.7 30.7) scale(2.77)" fill="none" stroke="${ink}" color="${ink}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${GLYPHS[glyph]}</g></svg>`,
  );
}

/** A made-up window in the plugin's colour; each shot arranges it a little differently. */
export function screenshotSvg(hue: Hue, index: number): string {
  const base = HUES[hue];
  const tint = mix(base, 255, 0.86);
  const soft = mix(base, 255, 0.6);
  const rows = Array.from({ length: 5 }, (_, row) => {
    const y = 150 + row * 92;
    const width = 420 - ((row + index) % 3) * 90;
    return `<rect x="330" y="${y}" width="860" height="72" rx="14" fill="#ffffff" stroke="#e6e7eb"/><rect x="354" y="${y + 20}" width="32" height="32" rx="9" fill="${row === index % 5 ? base : soft}"/><rect x="404" y="${y + 22}" width="${width}" height="11" rx="5.5" fill="#3a3a3f"/><rect x="404" y="${y + 42}" width="${width - 140}" height="9" rx="4.5" fill="#b9bac0"/>`;
  }).join('');
  const chart =
    index % 2 === 1
      ? `<rect x="330" y="150" width="860" height="440" rx="16" fill="#ffffff" stroke="#e6e7eb"/>${Array.from(
          { length: 12 },
          (_, bar) => {
            const height = 60 + ((bar * 53 + index * 31) % 260);
            return `<rect x="${380 + bar * 66}" y="${540 - height}" width="34" height="${height}" rx="7" fill="${bar % 4 === index % 4 ? base : soft}"/>`;
          },
        ).join('')}`
      : rows;
  return dataUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 800"><rect width="1280" height="800" fill="${tint}"/><rect x="40" y="40" width="1200" height="720" rx="22" fill="#f6f6f8" stroke="#dcdde2"/><rect x="40" y="40" width="250" height="720" rx="22" fill="#ecedf1"/><circle cx="76" cy="76" r="8" fill="#ff5f57"/><circle cx="102" cy="76" r="8" fill="#febc2e"/><circle cx="128" cy="76" r="8" fill="#28c840"/>${[
      0, 1, 2, 3, 4, 5,
    ]
      .map(
        (item) =>
          `<rect x="64" y="${130 + item * 44}" width="${150 - (item % 3) * 24}" height="12" rx="6" fill="${item === index % 6 ? base : '#c4c5cb'}"/>`,
      )
      .join(
        '',
      )}<rect x="330" y="84" width="300" height="22" rx="11" fill="#2a2a2e"/>${chart}<rect x="330" y="${index % 2 === 1 ? 620 : 630}" width="260" height="40" rx="20" fill="${base}"/></svg>`,
  );
}
