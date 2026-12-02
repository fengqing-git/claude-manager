import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { focusedDropOwner } from '@/features/claudeChat/kit/dropOwner';
import { isDialogOpen } from '@/features/claudeChat/kit/isDialogOpen';
import { isShown } from '@/features/claudeChat/kit/isShown';
import { useHost } from '@/ipc/DaemonProvider';
import { type DroppedPictures, readDropped } from '../chat/droppedPictures';

/**
 * Files dropped on the window while the focus is in the task's box (marked `data-drop-owner`):
 * they go to `onFiles` to be sorted. True while files hover over the window for this box.
 */
export function useSteerDrop(
  frame: RefObject<HTMLElement | null>,
  isEnabled: boolean,
  onFiles: (dropped: DroppedPictures) => void,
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
        void readDropped(host, event.files).then((dropped) => latest.current.onFiles(dropped));
      }),
    [host, frame],
  );

  return isOver;
}
