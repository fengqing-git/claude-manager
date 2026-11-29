import { useEffect } from 'react';

// The webview's own right-click menu (back, reload, save, print, inspect) has no place in an
// app. It stays only where it helps: in text being edited (cut, copy, paste, select all, and
// the terminal, whose hidden text field is how right-click pasting works), and on text the
// person selected (copy). The app's own context menus prevent the default themselves.

const TEXT_INPUTS = new Set(['text', 'search', 'email', 'url', 'tel', 'password', 'number', '']);

function isEditable(element: Element): boolean {
  const editable = element.closest('input, textarea, [contenteditable]');
  if (editable instanceof HTMLInputElement) {
    return TEXT_INPUTS.has(editable.getAttribute('type')?.toLowerCase() ?? '');
  }
  if (editable instanceof HTMLTextAreaElement) return true;
  return editable !== null && editable.getAttribute('contenteditable')?.toLowerCase() !== 'false';
}

function selectionTouches(selection: Selection, target: Element): boolean {
  for (let index = 0; index < selection.rangeCount; index += 1) {
    if (selection.getRangeAt(index).intersectsNode(target)) return true;
  }
  return false;
}

/** Whether the native menu belongs where the person right-clicked. */
export function allowsNativeMenu(target: EventTarget | null, selection: Selection | null): boolean {
  if (!(target instanceof Element)) return false;
  if (isEditable(target)) return true;
  return (
    selection !== null &&
    !selection.isCollapsed &&
    selection.toString().trim() !== '' &&
    selectionTouches(selection, target)
  );
}

/** Keeps the webview's menu out of everything but text, in every window of the app. */
export function useContextMenuGuard(): void {
  useEffect(() => {
    const onContextMenu = (event: MouseEvent) => {
      if (event.defaultPrevented) return;
      if (allowsNativeMenu(event.target, window.getSelection())) return;
      event.preventDefault();
    };
    window.addEventListener('contextmenu', onContextMenu);
    return () => window.removeEventListener('contextmenu', onContextMenu);
  }, []);
}
