/**
 * Runs `focus` once the menu or popover the keyboard is in has gone: its FocusScope first gives
 * the focus back to its trigger, in a frame queued as it unmounts, and would pull an earlier
 * move back.
 */
export function afterOverlayCloses(focus: () => void): void {
  const overlay = document.activeElement?.closest('[role="menu"], [role="dialog"]');
  if (!overlay) {
    focus();
    return;
  }
  const stop = () => {
    observer.disconnect();
    window.clearTimeout(deadline);
  };
  const observer = new MutationObserver(() => {
    if (overlay.isConnected) return;
    stop();
    requestAnimationFrame(focus);
  });
  const deadline = window.setTimeout(stop, 2000);
  observer.observe(document.body, { childList: true, subtree: true });
}
