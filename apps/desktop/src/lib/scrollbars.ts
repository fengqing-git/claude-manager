/** Left out of the app's own scrollbar style, so it always measures the system's. */
export const SCROLLBAR_PROBE_CLASS = 'cm-scrollbar-probe';

/**
 * Whether the system draws classic scrollbars, which stand beside the content on an opaque track
 * (macOS with "Show scroll bars: Always" or a mouse attached), rather than overlay ones that float
 * over it and fade away.
 */
export function hasClassicScrollbars(): boolean {
  const probe = document.createElement('div');
  probe.className = SCROLLBAR_PROBE_CLASS;
  probe.style.cssText =
    'position:absolute;top:-200px;left:-200px;width:100px;height:100px;overflow:scroll;visibility:hidden';
  document.body.append(probe);
  const width = probe.offsetWidth - probe.clientWidth;
  probe.remove();
  return width > 0;
}
