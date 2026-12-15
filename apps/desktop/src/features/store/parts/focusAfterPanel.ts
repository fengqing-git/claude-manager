/**
 * Remembers where the install panel was opened from, and gives back what to do when it closes.
 * react-aria returns the keyboard to the button that opened it; once that button has become
 * 「已安裝」 it is gone, and the keyboard would fall to the top of the window. It goes instead to
 * what stands for the plugin there: its card's name, or the page's title.
 */
export function focusAfterPanel(): () => void {
  const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const card = opener?.closest('article') ?? null;
  return () => {
    // Two frames: after react-aria's own attempt, which waits one.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        const active = document.activeElement;
        if (active && active !== document.body) return;
        const place = card?.isConnected
          ? card.querySelector<HTMLElement>('a[href]')
          : document.querySelector<HTMLElement>('h1[data-page-title]');
        place?.focus({ preventScroll: true });
      }),
    );
  };
}
