import { KeyRound } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DeveloperKey } from '@/ipc/types';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { SettingsRow } from '@/ui/SettingsGroup';
import styles from './Keys.module.css';
import { stateOf } from './keyDraft';
import { useKeyText } from './useKeyText';

export interface DeveloperKeyRowProps {
  devKey: DeveloperKey;
  now: number;
  onRevoke: (key: DeveloperKey) => void;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
}

/**
 * One key: its name and state, the first characters that tell it apart, what it may do, and
 * when it was made, runs out and was last used. Only a key still in use can be revoked.
 */
export function DeveloperKeyRow({ devKey, now, onRevoke, motion }: DeveloperKeyRowProps) {
  const { t } = useTranslation();
  const text = useKeyText();
  const state = stateOf(devKey, now);
  const scopes = text.scopes(devKey.scopes);
  const dates = text.dates(devKey, now).join(' · ');
  return (
    <SettingsRow {...motion} as="li" className={styles.row} data-state={state}>
      <div className={styles.item}>
        <span className={styles.glyph} aria-hidden="true">
          <KeyRound />
        </span>
        <div className={styles.text}>
          <span className={styles.heading}>
            <span className={styles.name} title={devKey.name}>
              {devKey.name}
            </span>
            <Chip variant={state === 'active' ? 'ok' : 'neutral'}>
              {t(`developer.keys.state.${state}`)}
            </Chip>
          </span>
          <span className={styles.detail} title={scopes}>
            <code className={styles.prefix}>{devKey.prefix}…</code>
            <span aria-hidden="true"> · </span>
            {scopes}
          </span>
          <span className={styles.detail} title={dates}>
            {dates}
          </span>
        </div>
        {state === 'active' && (
          <Button
            size="small"
            tone="danger"
            className={styles.revoke}
            aria-label={t('developer.keys.revokeNamed', { name: devKey.name })}
            onPress={() => onRevoke(devKey)}
          >
            {t('developer.keys.revoke')}
          </Button>
        )}
      </div>
    </SettingsRow>
  );
}
