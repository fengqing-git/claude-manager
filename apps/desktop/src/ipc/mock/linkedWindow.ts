import type { LinkedWindowInfo } from '../client';

const ICON = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs><linearGradient id="a" x1="0" y1="0" x2="0" y2="1"><stop stop-color="#5ac8fa"/><stop offset="1" stop-color="#0a6cff"/></linearGradient></defs><rect width="64" height="64" fill="url(#a)"/><path d="M20 24h24v16H20z" fill="none" stroke="#fff" stroke-width="4" stroke-linejoin="round"/><path d="M26 47h12" stroke="#fff" stroke-width="4" stroke-linecap="round"/></svg>`;

/** A linked window as the shell's program of one tells its page. */
export function mockLinkedWindow(bannerLabel = 'Ada'): LinkedWindowInfo {
  return {
    plugin: 'Weather',
    icon: { dataUrl: `data:image/svg+xml,${encodeURIComponent(ICON)}` },
    title: bannerLabel,
    bannerLabel,
    appearance: 'system',
    language: 'system',
  };
}

/** `?linked` previews the window of a linked computer; `?linked=<name>` says whose it is. */
export function linkedWindowFromUrl(): LinkedWindowInfo | null {
  if (typeof window === 'undefined') return null;
  const label = new URLSearchParams(window.location.search).get('linked');
  return label === null ? null : mockLinkedWindow(label || undefined);
}
