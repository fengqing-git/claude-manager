import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { focusedDropOwner } from '@/features/claudeChat/kit/dropOwner';
import { isDialogOpen } from '@/features/claudeChat/kit/isDialogOpen';
import { isShown } from '@/features/claudeChat/kit/isShown';
import { useHost } from '@/ipc/DaemonProvider';

/**
 * Files dropped on the window while the focus is in the task's box (marked `data-drop-owner`):
 * they go to `onFiles` to be sorted, with how many came as paths alone. True while files hover
 * over the window for this box.
 */
export function useSteerDrop(
  frame: RefObject<HTMLElement | null>,
  isEnabled: boolean,
  onFiles: (files: readonly File[], unreadable: number) => void,
): boolean {
  const host = useHost();
  const [isOver, setIsOver] = useState(false);
  const latest = useRef({ isEnabled, onFiles });
  useLayoutEffect(() => {
    latest.current = { isEnabled, onFiles };
  });

  useEffect(
    () =>
      host.onFileDrop((event) => {
        const element = frame.current;
        const isTaken =
          latest.current.isEnabled &&
          element !== null &&
          isShown(element) &&
          !isDialogOpen() &&
          focusedDropOwner() === element;
        if (event.phase === 'enter') {
          setIsOver(isTaken);
          return;
        }
        setIsOver(false);
        if (event.phase !== 'drop' || !isTaken) return;
        // The desktop shell hands over paths only, which the page cannot read.
        const files = event.files.flatMap((dropped) => (dropped.file ? [dropped.file] : []));
        latest.current.onFiles(files, event.files.length - files.length);
      }),
    [host, frame],
  );

  return isOver;
}
