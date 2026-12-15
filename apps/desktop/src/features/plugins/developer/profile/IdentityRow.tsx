import { Camera, ImagePlus, Trash2 } from 'lucide-react';
import { Button as AriaButton, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { DeveloperBadge } from '@/features/store/badges';
import type { StoreDeveloper } from '@/ipc/types';
import { Menu, MenuItem } from '@/ui/Menu';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Tooltip } from '@/ui/Tooltip';
import styles from './Profile.module.css';
import { ProfilePicture } from './ProfilePicture';
import { PROFILE_LIMITS } from './profileLinks';

export interface IdentityRowProps {
  developer: StoreDeveloper;
  avatar: string | null;
  isReadOnly: boolean;
  /** Sending a picture, or taking it off. */
  busy: 'choosing' | 'sending' | 'removing' | null;
  onChoose: () => void;
  onRemove: () => void;
}

/**
 * The developer as their plugin pages show them: the picture, which a menu on it changes or
 * takes off, and the name with its badge. The page only ever hands over the path of the
 * picture chosen; the daemon reads and checks it.
 */
export function IdentityRow({
  developer,
  avatar,
  isReadOnly,
  busy,
  onChoose,
  onRemove,
}: IdentityRowProps) {
  const { t } = useTranslation();
  const picture = (
    <ProfilePicture
      name={developer.name}
      avatar={avatar}
      isBusy={busy === 'sending' || busy === 'removing'}
    />
  );
  const hint =
    busy === 'sending'
      ? t('developer.profile.avatar.sending')
      : busy === 'removing'
        ? t('developer.profile.avatar.removing')
        : isReadOnly
          ? null
          : t('developer.profile.avatar.hint', {
              megabytes: PROFILE_LIMITS.avatarMegabytes,
            });
  return (
    <SettingsRow>
      <div className={styles.identity}>
        {isReadOnly ? (
          picture
        ) : (
          <MenuTrigger>
            <Tooltip content={t('developer.profile.avatar.change')}>
              <AriaButton
                className={styles.pictureButton}
                aria-label={t('developer.profile.avatar.change')}
                isDisabled={busy !== null}
              >
                {picture}
                <span className={styles.badge} aria-hidden="true">
                  <Camera />
                </span>
              </AriaButton>
            </Tooltip>
            <Menu placement="bottom start" aria-label={t('developer.profile.avatar.change')}>
              <MenuItem id="choose" icon={<ImagePlus />} onAction={onChoose}>
                {t('developer.profile.avatar.choose')}
              </MenuItem>
              <MenuItem id="remove" icon={<Trash2 />} isDisabled={!avatar} onAction={onRemove}>
                {t('developer.profile.avatar.remove')}
              </MenuItem>
            </Menu>
          </MenuTrigger>
        )}
        <div className={styles.who}>
          <span className={styles.nameLine}>
            <span className={styles.name} title={developer.name}>
              {developer.name}
            </span>
            <DeveloperBadge tier={developer.tier} />
          </span>
          {hint && <span className={styles.hint}>{hint}</span>}
        </div>
      </div>
    </SettingsRow>
  );
}
