import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { isDropClaimedElsewhere } from '@/features/claudeChat/kit/dropOwner';
import { isDialogOpen } from '@/features/claudeChat/kit/isDialogOpen';
import { isShown } from '@/features/claudeChat/kit/isShown';
import { useHost } from '@/ipc/DaemonProvider';
import { type DroppedPictures, readDropped } from './droppedPictures';

/**
 * Files dropped on the window while 駕駛員's box shows, unless a task's box holds the focus and so
 * the drop. True while files hover over the window for this box.
 */
export function useLeadDrop(
  frame: RefObject<HTMLElement | null>,
  isEnabled: boolean,
  onPictures: (pictures: DroppedPictures) => void,
): boolean {
  const host = useHost();
  const [isOver, setIsOver] = useState(false);
  const latest = useRef({ isEnabled, onPictures });
  useLayoutEffect(() => {
    latest.current = { isEnabled, onPictures };
  });

  useEffect(
    () =>
      host.onFileDrop((event) => {
        if (event.phase === 'over') return;
        const isTaken =
          latest.current.isEnabled &&
          isShown(frame.current) &&
          !isDialogOpen() &&
          !isDropClaimedElsewhere(frame.current);
        if (event.phase === 'enter') {
          setIsOver(isTaken);
          return;
        }
        setIsOver(false);
        if (event.phase !== 'drop' || !isTaken) return;
        void readDropped(host, event.files).then((pictures) => latest.current.onPictures(pictures));
      }),
    [host, frame],
  );

  return isOver;
}
