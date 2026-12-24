import { Ban, Check } from 'lucide-react';
import type { CSSProperties } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { useSettledPress } from '@/ui/useSettledPress';
import { isOffered } from '../data/pluginState';
import type { OfferState } from '../types';
import styles from './GetButton.module.css';

export interface GetButtonProps {
  state: OfferState;
  /** The plugin's name, so each button says which plugin it is for. */
  name: string;
  /** From 0 to 1 while an install or update runs. */
  progress?: number;
  onGet?: () => void;
  onUpdate?: () => void;
  onStop?: () => void;
  /** Points at the line saying why it can't be had now. */
  describedBy?: string;
  size?: 'regular' | 'large';
  className?: string;
}

/**
 * The store's capsule: 「取得」 and 「更新」 in a light accent, 「已安裝」 in grey with a check,
 * and a ring that fills while it installs. Under maintenance it rests, never red; only a
 * plugin Claude Manager stopped reads red.
 */
export function GetButton({
  state,
  name,
  progress,
  onGet,
  onUpdate,
  onStop,
  describedBy,
  size = 'regular',
  className,
}: GetButtonProps) {
  const { t } = useTranslation();
  const isRunning = progress !== undefined;
  // 「取得」 opens the install panel first, so a second press never finds the ring in its place.
  const press = useSettledPress(
    isRunning && state === 'update',
    isRunning ? onStop : state === 'update' ? onUpdate : onGet,
  );
  if (progress !== undefined) {
    const percent = Math.round(progress * 100);
    return (
      <Button
        className={classNames(styles.ring, className)}
        data-size={size}
        aria-label={t(state === 'update' ? 'store.get.stopUpdate' : 'store.get.stop', { name })}
        aria-describedby={describedBy}
        isDisabled={!onStop}
        style={{ '--_share': progress } as CSSProperties}
        {...press}
      >
        <span className={styles.track} aria-hidden="true" />
        <span className={styles.stop} aria-hidden="true" />
        <span className="visually-hidden">{t('store.get.progress', { percent })}</span>
      </Button>
    );
  }
  if (state === 'installed' || state === 'blocked') {
    return (
      <span className={classNames(styles.get, className)} data-size={size} data-state={state}>
        {state === 'blocked' ? <Ban aria-hidden="true" /> : <Check aria-hidden="true" />}
        {t(`store.get.${state}`)}
      </span>
    );
  }
  const offered = isOffered(state);
  const label = state === 'update' ? t('store.get.update') : t('store.get.get');
  return (
    <Button
      className={classNames(styles.get, className)}
      data-size={size}
      data-state={state}
      isDisabled={!offered}
      aria-label={t('store.get.named', { action: label, name })}
      aria-describedby={describedBy}
      {...press}
    >
      {label}
    </Button>
  );
}
