/** Whether an element is on screen: other tabs and accounts can stay mounted behind the active one. */
export function isShown(element: Element | null): boolean {
  if (!element) return false;
  return element.checkVisibility?.({ visibilityProperty: true, checkVisibilityCSS: true }) ?? true;
}
