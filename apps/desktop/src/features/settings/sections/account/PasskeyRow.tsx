import { Trash } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { MethodMark } from '@/features/auth/MethodMark';
import type { Passkey } from '@/ipc/types';
import { formatDate } from '@/lib/format';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { SettingsRow } from '@/ui/SettingsGroup';
import styles from './SignInGroups.module.css';

const WEEK = 7 * 24 * 3_600_000;

export interface PasskeyRowProps {
  passkey: Passkey;
  now: number;
  onRemove: (passkey: Passkey) => void;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
}

/** One passkey: its name, when it was made and last used, and removing it. */
export function PasskeyRow({ passkey, now, onRemove, motion }: PasskeyRowProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const lastUsed = passkey.lastUsedAt;
  const used = lastUsed
    ? t('accountSection.passkeys.lastUsed', {
        time:
          now - Date.parse(lastUsed) < WEEK
            ? format.relative(lastUsed, now)
            : formatDate(lastUsed, format.locale),
      })
    : t('accountSection.passkeys.neverUsed');
  const created = t('accountSection.passkeys.created', {
    date: formatDate(passkey.createdAt, format.locale),
  });
  const details = `${created} · ${used}`;
  return (
    <SettingsRow {...motion} as="li" className={styles.row}>
      <div className={styles.item}>
        <span className={styles.glyph} aria-hidden="true">
          <MethodMark method="passkey" />
        </span>
        <div className={styles.text}>
          <span className={styles.name} title={passkey.name}>
            {passkey.name}
          </span>
          <span className={styles.detail} title={details}>
            {details}
          </span>
        </div>
        <IconButton
          size="small"
          label={t('accountSection.passkeys.remove', { name: passkey.name })}
          icon={<Trash />}
          onPress={() => onRemove(passkey)}
        />
      </div>
    </SettingsRow>
  );
}
