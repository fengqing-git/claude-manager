import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { ApiError, InstanceId } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { sniffImageType } from '../composerFiles';
import { imageUrl, releaseImage } from '../kit/imageBlobs';

export interface SharedPicture {
  url: string;
  /** The file's size now. */
  bytes: number;
}

/**
 * A picture of `account`'s, read from the shared folder it is in when asked for, and let go of when
 * closed. What keeps it from opening is told here.
 */
export function useSharedPicture(account: InstanceId | null, path: string | null) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const { data: accounts } = useInstances();
  const [picture, setPicture] = useState<SharedPicture | null>(null);
  const [isOpening, setIsOpening] = useState(false);
  const isGone = useRef(false);

  useEffect(() => {
    isGone.current = false;
    return () => {
      isGone.current = true;
    };
  }, []);
  useEffect(() => {
    if (picture) return () => releaseImage(picture.url);
  }, [picture]);

  const refuse = (error: ApiError) => {
    const name = accounts?.find((view) => view.instance.id === account)?.instance.name ?? '';
    const reason = error.params?.reason;
    if (error.code === 'folder_not_shared') {
      showToast({
        title: t('chat.picture.notSharedTitle'),
        description: t('chat.picture.notShared', { name }),
        tone: 'error',
      });
    } else if (error.code === 'not_found') {
      showToast({
        title: t('chat.links.notFoundTitle'),
        description: t('chat.links.notFound', { path: path ?? '' }),
        tone: 'error',
      });
    } else if (reason === 'tooLarge' || reason === 'notPicture') {
      showToast({ title: t(`chat.picture.${reason}`), tone: 'error' });
    } else {
      showError(error, account === null ? undefined : { instanceId: account });
    }
  };

  const open = async () => {
    if (account === null || path === null || isOpening) return;
    setIsOpening(true);
    try {
      const file = await host.readSharedImage(account, path);
      const head = new Uint8Array(await file.slice(0, 12).arrayBuffer());
      const blob = file.slice(0, file.size, sniffImageType(head) ?? '');
      if (!isGone.current) setPicture({ url: imageUrl(blob), bytes: file.size });
    } catch (error) {
      if (!isGone.current) refuse(toApiError(error));
    } finally {
      if (!isGone.current) setIsOpening(false);
    }
  };
  const close = useCallback(() => setPicture(null), []);

  return { picture, isOpening, open, close };
}
