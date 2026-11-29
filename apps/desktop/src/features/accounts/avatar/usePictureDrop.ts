import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { isInFrontDialog } from '@/features/claudeChat/kit/isDialogOpen';
import { isShown } from '@/features/claudeChat/kit/isShown';
import type { DropPosition, DroppedFile, DroppedPictureUse } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { apiError, toApiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';

export interface PictureDrop {
  /** Files are being dragged over the window, and a drop would be taken. */
  isArmed: boolean;
  /** …and the pointer is over the well itself. */
  isOver: boolean;
}

/** Room around the well that still counts as over it. */
const SLOP = 8;

function isOver(element: Element | null, position: DropPosition | undefined): boolean {
  if (!element || !position) return false;
  const box = element.getBoundingClientRect();
  return (
    position.x >= box.left - SLOP &&
    position.x <= box.right + SLOP &&
    position.y >= box.top - SLOP &&
    position.y <= box.bottom + SLOP
  );
}

/** Why the shell would not read a dropped file, as the person can act on it. */
function readFailure(error: unknown, name: string): ApiError {
  const failure = toApiError(error);
  if (failure.code === 'not_found') return { ...failure, params: { reference: name } };
  return apiError('avatar_invalid', failure.message);
}

const LOOKS_LIKE_PICTURE = /\.(png|jpe?g|webp|gif|heic|heif|avif)$/i;

/** The first item of a drop that could be a picture, else the first: it is checked anyway. */
function pictureOf(files: readonly DroppedFile[]): DroppedFile | undefined {
  return (
    files.find(
      (file) => file.file?.type.startsWith('image/') || LOOKS_LIKE_PICTURE.test(file.name),
    ) ?? files[0]
  );
}

/**
 * A picture dragged from this computer onto the window, for the avatar well `target` while it
 * shows and no other dialog is in front of its sheet: a drop anywhere counts, and the well
 * lights up more under the pointer. The desktop shell hands over paths, which it reads back,
 * as large as `purpose` allows.
 */
export function usePictureDrop(
  target: RefObject<Element | null>,
  onPicture: (file: Blob) => void,
  onError: (error: ApiError) => void,
  purpose: DroppedPictureUse = 'avatar',
): PictureDrop {
  const host = useHost();
  const [state, setState] = useState<PictureDrop>({ isArmed: false, isOver: false });
  const latest = useRef({ onPicture, onError });
  useLayoutEffect(() => {
    latest.current = { onPicture, onError };
  });

  useEffect(
    () =>
      host.onFileDrop((event) => {
        const element = target.current;
        const isTaken = element !== null && isShown(element) && isInFrontDialog(element);
        if (event.phase === 'enter' || event.phase === 'over') {
          const next = { isArmed: isTaken, isOver: isTaken && isOver(element, event.position) };
          setState((current) =>
            current.isArmed === next.isArmed && current.isOver === next.isOver ? current : next,
          );
          return;
        }
        setState({ isArmed: false, isOver: false });
        if (event.phase !== 'drop' || !isTaken) return;
        const dropped = pictureOf(event.files);
        if (dropped?.file) latest.current.onPicture(dropped.file);
        else if (dropped?.path) {
          host.readDroppedImage(dropped.path, purpose).then(
            (blob) => latest.current.onPicture(blob),
            (error: unknown) => latest.current.onError(readFailure(error, dropped.name)),
          );
        }
      }),
    [host, target, purpose],
  );

  return state;
}
