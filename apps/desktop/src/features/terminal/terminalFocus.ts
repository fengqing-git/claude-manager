import { isBrowsingConversations } from './listFocus';

/** Menu overlays restore their trigger's focus after unmounting; a tab waits for that. */
interface FocusRequest {
  tabId: string;
  overlay: Element | null;
  dispose: () => void;
  cleanups: Array<() => void>;
}

let pending: FocusRequest | null = null;
const listeners = new Map<string, () => void>();

export function requestTerminalFocus(
  tabId: string,
  origin: Element | null = document.activeElement,
): void {
  pending?.dispose();
  const cleanups: Array<() => void> = [];
  const request: FocusRequest = {
    tabId,
    overlay: origin?.closest('[role="menu"], [role="dialog"], [role="listbox"]') ?? null,
    cleanups,
    dispose() {
      for (const cleanup of cleanups.splice(0)) cleanup();
      if (pending === request) pending = null;
    },
  };
  const cancel = () => request.dispose();
  const navigate = (event: KeyboardEvent) => {
    if (
      event.key === 'Tab' ||
      event.key === 'Escape' ||
      event.ctrlKey ||
      event.metaKey ||
      event.altKey
    )
      cancel();
  };
  document.addEventListener('pointerdown', cancel, true);
  document.addEventListener('keydown', navigate, true);
  window.addEventListener('blur', cancel);
  const deadline = window.setTimeout(cancel, 1000);
  cleanups.push(() => {
    document.removeEventListener('pointerdown', cancel, true);
    document.removeEventListener('keydown', navigate, true);
    window.removeEventListener('blur', cancel);
    window.clearTimeout(deadline);
  });
  pending = request;
  listeners.get(tabId)?.();
}

/** One focus attempt per opening or remount; boot progress and Ready never request focus. */
export function subscribeTerminalFocus(
  tabId: string,
  element: HTMLElement,
  focus: () => void,
  isCurrent: () => boolean = () => true,
): () => void {
  let disposed = false;
  let requested = false;
  const origin = document.activeElement;
  const take = () => {
    const request = pending;
    if (!request || request.tabId !== tabId || disposed) return;
    requested = true;
    let frame: number | null = null;
    const attempt = () => {
      if (disposed || pending !== request || request.overlay?.isConnected || frame !== null) return;
      // FocusScope queued its restore frame before the mutation observer runs.
      frame = requestAnimationFrame(() => {
        if (pending !== request || disposed) return;
        request.dispose();
        if (element.isConnected && isCurrent()) focus();
      });
    };
    const observer = new MutationObserver(attempt);
    if (request.overlay?.isConnected)
      observer.observe(document.body, { childList: true, subtree: true });
    request.cleanups.push(() => {
      observer.disconnect();
      if (frame !== null) cancelAnimationFrame(frame);
    });
    attempt();
  };
  listeners.set(tabId, take);
  take();
  queueMicrotask(() => {
    // Out of sight it asks for nothing; shown while the keyboard is busy with the conversation
    // list, it leaves the focus there.
    if (disposed || requested || pending || !isCurrent() || isBrowsingConversations()) return;
    requestTerminalFocus(tabId, origin);
  });
  return () => {
    disposed = true;
    if (listeners.get(tabId) === take) listeners.delete(tabId);
    if (pending?.tabId === tabId) pending.dispose();
  };
}
