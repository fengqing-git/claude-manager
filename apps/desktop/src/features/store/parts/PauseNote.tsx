import { CircleSlash, MonitorUp, ShieldX, Wrench } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import type { OfferState } from '../types';
import styles from './PauseNote.module.css';

export type PausedState = Extract<
  OfferState,
  'maintenance' | 'needsNewerApp' | 'unsupported' | 'blocked'
>;

export function isPaused(state: OfferState): state is PausedState {
  return (
    state === 'maintenance' ||
    state === 'needsNewerApp' ||
    state === 'unsupported' ||
    state === 'blocked'
  );
}

const ICONS = {
  maintenance: Wrench,
  needsNewerApp: MonitorUp,
  unsupported: CircleSlash,
  blocked: ShieldX,
} as const;

export interface PauseNoteProps {
  id?: string;
  state: PausedState;
  /** The lowest app version it needs, for `needsNewerApp`. */
  minApp?: string;
  /** Why Claude Manager stopped it, for `blocked`, as the server signed it. */
  reason?: string;
  /**
   * What its publisher says about the maintenance, for `maintenance`, in place of the app's own
   * sentence: their words, shown as plain text.
   */
  publisherNote?: string | null;
  /** Says all of it rather than two lines, where there is room. */
  isFull?: boolean;
  className?: string;
}

/**
 * Why a plugin can't be had or run right now, calmly: maintenance gets an amber wrench, a
 * version mismatch a grey mark, and only a plugin Claude Manager stopped reads red. It takes
 * the place of the one-line summary.
 */
export function PauseNote({
  id,
  state,
  minApp,
  reason,
  publisherNote,
  isFull,
  className,
}: PauseNoteProps) {
  const { t } = useTranslation();
  const Icon = ICONS[state];
  const text =
    state === 'blocked'
      ? reason?.trim() || t('store.pause.blockedNote')
      : state === 'needsNewerApp'
        ? t('store.pause.needsNewerAppNote', { version: minApp ?? '' })
        : state === 'maintenance'
          ? publisherNote?.trim() || t('store.pause.maintenanceNote')
          : t(`store.pause.${state}Note`);
  return (
    <p
      id={id}
      className={classNames(styles.note, className)}
      data-state={state}
      data-full={isFull || undefined}
    >
      <span className={styles.tag}>
        <Icon aria-hidden="true" />
        {t(`store.pause.${state}`)}
      </span>
      <span className={styles.text}>{text}</span>
    </p>
  );
}
