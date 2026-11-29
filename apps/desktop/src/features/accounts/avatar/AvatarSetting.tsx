import { type ChangeEvent, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AvatarCropSheet } from '@/features/avatarCrop/AvatarCropSheet';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { ApiError, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { SettingsRow } from '@/ui/SettingsGroup';
import fields from '../fields.module.css';
import styles from './AvatarSetting.module.css';
import { AvatarWell } from './AvatarWell';
import { PICTURE_ACCEPT, type Picture, readPicture } from './pictureFile';
import { usePictureDrop } from './usePictureDrop';
import { usePicturePaste } from './usePicturePaste';
import { useSavePicture } from './useSavePicture';

/**
 * 「頭像」: the account's picture, from the file panel, a drop on the window or a paste, framed in
 * a crop sheet before it is kept; or 「移除」 for its initial on its color again. What went wrong
 * goes to `onProblem`, shown under the group.
 */
export function AvatarSetting({
  view,
  onProblem,
}: {
  view: InstanceView;
  onProblem: (problem: ApiError | null) => void;
}) {
  const { t } = useTranslation();
  const { instance } = view;
  const well = useRef<HTMLButtonElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const [picked, setPicked] = useState<Picture | null>(null);
  const save = useSavePicture(instance.id);
  const clear = useInstanceMutation('instance.clearAvatar', {
    onSuccess: () => {
      onProblem(null);
      well.current?.focus();
    },
    onError: (error) => onProblem(toApiError(error)),
  });

  const take = (file: Blob) => {
    readPicture(file).then(
      (picture) => {
        onProblem(null);
        setPicked(picture);
      },
      (error: unknown) => onProblem(toApiError(error)),
    );
  };
  const drop = usePictureDrop(well, take, onProblem);
  usePicturePaste(well, take);

  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // The same file can be chosen again after cancelling.
    event.target.value = '';
    if (file) take(file);
  };
  const choose = () => fileInput.current?.click();

  return (
    <SettingsRow
      label={t('accountAvatar.label')}
      description={
        drop.isArmed ? (
          <span className={styles.dropHint}>{t('accountAvatar.dropHint')}</span>
        ) : (
          t('accountAvatar.hint')
        )
      }
    >
      <div className={classNames(fields.control, styles.control)}>
        <AvatarWell instance={instance} drop={drop} wellRef={well} onPress={choose} />
        <div className={styles.actions}>
          <Button size="small" onPress={choose}>
            {t('accountAvatar.choose')}
          </Button>
          {instance.avatar !== null && (
            <Button
              size="small"
              aria-label={t('accountAvatar.removeLabel')}
              isPending={clear.isPending}
              onPress={() => clear.mutate({ instance: instance.id })}
            >
              {t('accountAvatar.remove')}
            </Button>
          )}
        </div>
        <input ref={fileInput} type="file" accept={PICTURE_ACCEPT} hidden onChange={onPick} />
      </div>
      {picked && (
        <AvatarCropSheet
          file={picked.file}
          shape="roundedSquare"
          invalidHint={t('accountAvatar.rules')}
          onSave={(cropped) => save(picked, cropped)}
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) setPicked(null);
          }}
        />
      )}
    </SettingsRow>
  );
}

/** A picture that could not be read or kept, with the account's own rules for pictures. */
export function PictureProblem({ error, instanceId }: { error: ApiError; instanceId: string }) {
  const { t } = useTranslation();
  return (
    <ErrorNotice
      error={error}
      hint={error.code === 'avatar_invalid' ? t('accountAvatar.rules') : undefined}
      instanceId={instanceId}
    />
  );
}
