import { useSyncExternalStore } from 'react';

export type ResolvedTheme = 'light' | 'dark';

function resolve(): ResolvedTheme {
  const theme = document.documentElement.dataset.theme;
  if (theme === 'dark' || theme === 'light') return theme;
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
}

function subscribe(listener: () => void): () => void {
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  media.addEventListener('change', listener);
  const observer = new MutationObserver(listener);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  return () => {
    media.removeEventListener('change', listener);
    observer.disconnect();
  };
}

/** The theme the app renders in right now, for code that needs concrete colors (xterm). */
export function useResolvedTheme(): ResolvedTheme {
  return useSyncExternalStore(subscribe, resolve, () => 'light');
}
