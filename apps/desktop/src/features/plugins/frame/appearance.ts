import { currentLanguage } from '@/i18n';
import type { PluginAppearance } from './protocol';

// The `--cm-*` variables a plugin's page gets (`docs/desktop.md`, 插件畫面): names stay once published; values are
// the app's tokens as the page shows them right now, colors as rgb()/rgba() and lengths in px.

type Kind = 'color' | 'radius' | 'length' | 'font' | 'size';

/** Each published variable, the app token behind it, and what kind of value it holds. */
export const VARIABLES: readonly (readonly [name: string, token: string, kind: Kind])[] = [
  ['--cm-background', '--color-content', 'color'],
  ['--cm-card', '--color-surface-pane', 'color'],
  ['--cm-field', '--color-field', 'color'],
  ['--cm-control', '--color-control', 'color'],
  ['--cm-separator', '--color-separator', 'color'],
  ['--cm-border', '--color-border', 'color'],
  ['--cm-text', '--color-text', 'color'],
  ['--cm-text-secondary', '--color-text-secondary', 'color'],
  ['--cm-text-disabled', '--color-text-disabled', 'color'],
  ['--cm-accent', '--color-accent', 'color'],
  ['--cm-on-accent', '--color-accent-text', 'color'],
  ['--cm-link', '--color-link', 'color'],
  ['--cm-success', '--color-ok', 'color'],
  ['--cm-warning', '--color-warn', 'color'],
  ['--cm-danger', '--color-danger', 'color'],
  ['--cm-focus', '--color-focus', 'color'],
  ['--cm-radius-small', '--radius-chip', 'radius'],
  ['--cm-radius-medium', '--radius-field', 'radius'],
  ['--cm-radius-large', '--radius-card', 'radius'],
  ['--cm-space', '--space-4', 'length'],
  ['--cm-font', '--font-ui', 'font'],
  ['--cm-font-mono', '--font-mono', 'font'],
  ['--cm-font-size-small', '--text-secondary', 'size'],
  ['--cm-font-size-body', '--text-body', 'size'],
  ['--cm-font-size-large', '--text-subheading', 'size'],
  ['--cm-font-size-title', '--text-page-title', 'size'],
];

const PROPERTY: Record<Kind, string> = {
  color: 'color',
  radius: 'border-top-left-radius',
  length: 'padding-left',
  font: 'font-family',
  size: 'font-size',
};

const RGB = /^rgba?\(/;

/** Any CSS color as rgb()/rgba(), through a canvas when the browser computed another form. */
function toRgb(color: string, canvas: () => CanvasRenderingContext2D | null): string {
  // Already plain, or nothing a canvas could read (an engine that resolves no variables).
  if (RGB.test(color) || color === '' || color.startsWith('var(')) return color;
  const context = canvas();
  if (!context) return color;
  context.clearRect(0, 0, 1, 1);
  context.fillStyle = color;
  context.fillRect(0, 0, 1, 1);
  const [red, green, blue, alpha] = context.getImageData(0, 0, 1, 1).data;
  const opacity = Math.round(((alpha ?? 255) / 255) * 1000) / 1000;
  return opacity === 1
    ? `rgb(${red}, ${green}, ${blue})`
    : `rgba(${red}, ${green}, ${blue}, ${opacity})`;
}

function colorCanvas(): CanvasRenderingContext2D | null {
  try {
    const canvas = document.createElement('canvas');
    canvas.width = 1;
    canvas.height = 1;
    return canvas.getContext('2d', { willReadFrequently: true });
  } catch {
    return null;
  }
}

/** The variables' values in `root`'s current theme and language. */
export function computeVariables(root: HTMLElement = document.body): Record<string, string> {
  const probe = document.createElement('div');
  probe.setAttribute('aria-hidden', 'true');
  probe.style.cssText =
    'position:absolute;inset:0 auto auto 0;width:0;height:0;overflow:hidden;visibility:hidden;pointer-events:none';
  const probes = VARIABLES.map(([, token, kind]) => {
    const element = document.createElement('span');
    element.style.setProperty(PROPERTY[kind], `var(${token})`);
    probe.append(element);
    return element;
  });
  root.append(probe);
  let context: CanvasRenderingContext2D | null | undefined;
  const canvas = () => {
    context ??= colorCanvas();
    return context;
  };
  const values: Record<string, string> = {};
  VARIABLES.forEach(([name, , kind], index) => {
    const element = probes[index];
    if (!element) return;
    const value = getComputedStyle(element).getPropertyValue(PROPERTY[kind]).trim();
    values[name] = kind === 'color' ? toRgb(value, canvas) : value;
  });
  probe.remove();
  return values;
}

function resolvedTheme(): 'light' | 'dark' {
  const theme = document.documentElement.dataset.theme;
  if (theme === 'dark' || theme === 'light') return theme;
  return window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
}

/** What a plugin's page is told about the app's look now. */
export function pluginAppearance(): PluginAppearance {
  return {
    theme: resolvedTheme(),
    locale: currentLanguage(),
    reducedMotion: window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true,
    variables: computeVariables(),
  };
}

/**
 * Calls `listener` when what `pluginAppearance` reads changes: the theme, the language (with
 * the type sizes), reduced motion, or the system's colors.
 */
export function onAppearanceChange(listener: () => void): () => void {
  const root = document.documentElement;
  const observer = new MutationObserver(listener);
  observer.observe(root, {
    attributes: true,
    attributeFilter: ['data-theme', 'lang', 'data-transparency'],
  });
  const queries = [
    '(prefers-color-scheme: dark)',
    '(prefers-reduced-motion: reduce)',
    '(prefers-contrast: more)',
  ]
    .map((query) => window.matchMedia?.(query))
    .filter((query): query is MediaQueryList => query !== undefined);
  for (const query of queries) query.addEventListener('change', listener);
  return () => {
    observer.disconnect();
    for (const query of queries) query.removeEventListener('change', listener);
  };
}
