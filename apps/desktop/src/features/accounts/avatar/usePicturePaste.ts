import { type RefObject, useEffect, useLayoutEffect, useRef } from 'react';
import { isInFrontDialog } from '@/features/claudeChat/kit/isDialogOpen';
import { isShown } from '@/features/claudeChat/kit/isShown';

function isEditable(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || target.closest('input, textarea, [contenteditable]') !== null)
  );
}

/**
 * A picture pasted (⌘V) while the avatar well `target` shows and its sheet is in front: with the
 * well focused, or anything else there that doesn't take text itself.
 */
export function usePicturePaste(
  target: RefObject<Element | null>,
  onPicture: (file: Blob) => void,
) {
  const latest = useRef(onPicture);
  useLayoutEffect(() => {
    latest.current = onPicture;
  });

  useEffect(() => {
    const isTaken = (event: Event) => {
      const element = target.current;
      return (
        element !== null &&
        isShown(element) &&
        isInFrontDialog(element) &&
        !isEditable(event.target)
      );
    };
    // WebKit enables Paste where nothing is editable only if this event is cancelled.
    const onBeforePaste = (event: Event) => {
      if (isTaken(event)) event.preventDefault();
    };
    const onPaste = (event: ClipboardEvent) => {
      if (!isTaken(event)) return;
      const picture = [...(event.clipboardData?.files ?? [])].find((file) =>
        file.type.startsWith('image/'),
      );
      if (!picture) return;
      event.preventDefault();
      latest.current(picture);
    };
    document.addEventListener('beforepaste', onBeforePaste);
    document.addEventListener('paste', onPaste);
    return () => {
      document.removeEventListener('beforepaste', onBeforePaste);
      document.removeEventListener('paste', onPaste);
    };
  }, [target]);
}
