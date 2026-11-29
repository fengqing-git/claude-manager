import { type RefObject, useState } from 'react';
import { readPicture } from '@/features/accounts/avatar/pictureFile';
import { type PictureDrop, usePictureDrop } from '@/features/accounts/avatar/usePictureDrop';
import { usePicturePaste } from '@/features/accounts/avatar/usePicturePaste';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { usePreferencesMutation } from '@/ipc/mutations';
import type { ApiError } from '@/ipc/types';
import { MAX_WALLPAPER_BYTES, uploadWallpaper, wallpaperBytes } from './wallpaperFile';

export interface WallpaperIntake {
  /** Checks a file and keeps it as the wallpaper. */
  take: (file: Blob) => void;
  remove: () => void;
  drop: PictureDrop;
  isSaving: boolean;
  isRemoving: boolean;
  problem: ApiError | null;
}

/**
 * Pictures for the wallpaper from the file panel, a drop anywhere on the window or a paste,
 * while `target` shows, of up to 50 MiB. A picture is kept as soon as it is read: the window
 * shows it at once, and 「移除」 undoes it.
 */
export function useWallpaperIntake(target: RefObject<Element | null>): WallpaperIntake {
  const client = useDaemon();
  const [problem, setProblem] = useState<ApiError | null>(null);
  const [isReading, setIsReading] = useState(false);
  const save = usePreferencesMutation('wallpaper.set');
  const clear = usePreferencesMutation('wallpaper.clear', {
    onSuccess: () => setProblem(null),
    onError: (error) => setProblem(toApiError(error)),
  });

  const take = (file: Blob) => {
    setProblem(null);
    setIsReading(true);
    readPicture(file, MAX_WALLPAPER_BYTES)
      .then(wallpaperBytes)
      .then((bytes) => uploadWallpaper(client, bytes))
      .then((upload) => save.mutateAsync({ upload }))
      .catch((error: unknown) => setProblem(toApiError(error)))
      .finally(() => setIsReading(false));
  };
  const drop = usePictureDrop(target, take, setProblem, 'wallpaper');
  usePicturePaste(target, take);

  return {
    take,
    remove: () => clear.mutate(null),
    drop,
    isSaving: isReading || save.isPending,
    isRemoving: clear.isPending,
    problem,
  };
}
