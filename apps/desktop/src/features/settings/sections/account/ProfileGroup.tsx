import { Camera, ImagePlus, Trash2 } from 'lucide-react';
import { type ChangeEvent, useEffect, useRef, useState } from 'react';
import { Button as AriaButton, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AvatarCropSheet } from '@/features/avatarCrop/AvatarCropSheet';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { UserAvatar } from '@/features/membership/UserAvatar';
import { apiError } from '@/ipc/errors';
import { useAuthMutation } from '@/ipc/mutations';
import type { ApiError, AuthUser } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Menu, MenuItem } from '@/ui/Menu';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Tooltip } from '@/ui/Tooltip';
import { exportAvatar } from './exportAvatar';
import styles from './ProfileGroup.module.css';
import { AVATAR_TYPES, isUsableAvatar } from './profile';
import { UsernameEditor } from './UsernameEditor';

/** The person: their picture (change, remove), their name (edit in place), their email. */
export function ProfileGroup({ user }: { user: AuthUser }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const fileInput = useRef<HTMLInputElement>(null);
  const editSlot = useRef<HTMLSpanElement>(null);
  const [isEditing, setEditing] = useState(false);
  const [picked, setPicked] = useState<File | null>(null);
  const [pictureError, setPictureError] = useState<ApiError | null>(null);
  const remove = useAuthMutation('profile.removeAvatar', { onError: (error) => showError(error) });
  const save = useAuthMutation('profile.setAvatar');

  // Editing ends where it began, on 「編輯」.
  const wasEditing = useRef(false);
  useEffect(() => {
    if (wasEditing.current && !isEditing) editSlot.current?.querySelector('button')?.focus();
    wasEditing.current = isEditing;
  }, [isEditing]);

  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    // The same file can be chosen again after cancelling.
    event.target.value = '';
    if (!file) return;
    if (!isUsableAvatar(file)) {
      setPictureError(apiError('avatar_invalid', 'the picture cannot be used'));
      return;
    }
    setPictureError(null);
    setPicked(file);
  };

  return (
    <div className={styles.group}>
      <SettingsGroup>
        <SettingsRow>
          <div className={styles.profile}>
            <MenuTrigger>
              <Tooltip content={t('accountSection.changePicture')}>
                <AriaButton
                  className={styles.avatarButton}
                  aria-label={t('accountSection.changePicture')}
                >
                  <UserAvatar user={user} size={52} />
                  <span className={styles.badge} aria-hidden="true">
                    <Camera />
                  </span>
                </AriaButton>
              </Tooltip>
              <Menu placement="bottom start" aria-label={t('accountSection.changePicture')}>
                <MenuItem
                  id="choose"
                  icon={<ImagePlus />}
                  onAction={() => fileInput.current?.click()}
                >
                  {t('accountSection.choosePicture')}
                </MenuItem>
                <MenuItem
                  id="remove"
                  icon={<Trash2 />}
                  isDisabled={!user.avatar}
                  onAction={() => remove.mutate(null)}
                >
                  {t('accountSection.removePicture')}
                </MenuItem>
              </Menu>
            </MenuTrigger>
            <div className={styles.identity}>
              {isEditing ? (
                <UsernameEditor username={user.username} onDone={() => setEditing(false)} />
              ) : (
                <p className={styles.name}>{user.username}</p>
              )}
              <p className={`${styles.email} selectable`}>{user.email}</p>
            </div>
            {!isEditing && (
              <span ref={editSlot} className={styles.editSlot}>
                <Button
                  size="small"
                  aria-label={t('accountSection.editName')}
                  onPress={() => setEditing(true)}
                >
                  {t('common.edit')}
                </Button>
              </span>
            )}
          </div>
        </SettingsRow>
      </SettingsGroup>
      <input ref={fileInput} type="file" accept={AVATAR_TYPES.join(',')} hidden onChange={onPick} />
      {pictureError && <ErrorNotice error={pictureError} />}
      {picked && (
        <AvatarCropSheet
          file={picked}
          shape="circle"
          onSave={async ({ image, rect }) =>
            save.mutateAsync(await exportAvatar(image, rect, picked.type))
          }
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) setPicked(null);
          }}
        />
      )}
    </div>
  );
}
