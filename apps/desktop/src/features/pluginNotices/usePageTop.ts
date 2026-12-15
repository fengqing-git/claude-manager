import { useLayoutEffect, useState } from 'react';

/**
 * Where the page starts, below the app's banners (0 with none), followed while `isActive`:
 * plugins' notifications sit under it, so they never cover what a banner says.
 */
export function usePageTop(isActive: boolean): number {
  const [top, setTop] = useState(0);
  useLayoutEffect(() => {
    if (!isActive) return;
    const main = document.getElementById('main');
    if (!main) return;
    // Banners take room from the page, so they come and go as its size changes.
    const measure = () => setTop(Math.max(0, Math.round(main.getBoundingClientRect().top)));
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(main);
    return () => observer.disconnect();
  }, [isActive]);
  return top;
}
