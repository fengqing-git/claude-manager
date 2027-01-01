import type { LucideIcon } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import transcript from '../ChatTranscript.module.css';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { ExpandButton } from '../tools/ExpandButton';
import styles from '../transcript/TurnErrorRow.module.css';

export interface FailureRowProps {
  itemId: string;
  /** A limit is no failure and is not drawn as one: it only takes time. */
  tone: 'failed' | 'limit';
  glyph: LucideIcon;
  /** What happened, in one sentence. */
  said: ReactNode;
  /** What it means or what to do, under that; `id` is for what the line describes. */
  hint?: { id: string; words: ReactNode } | null;
  /** The program's or the service's own words, folded away. */
  detail?: string;
  children?: ReactNode;
}

/** A turn that ended in an error this app has words for, with the ways on beside it. */
export function FailureRow(props: FailureRowProps) {
  const { itemId, tone, glyph: Glyph, said, hint, detail, children } = props;
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const words = useId();
  useOpenOnFind(() => setIsOpen(true), itemId);
  return (
    <div className={styles.row} data-item-id={itemId} data-kind={tone}>
      <Glyph {...ICON_SM} className={styles.glyph} />
      <div className={styles.words}>
        <p className={styles.said} role="alert">
          {said}
        </p>
        {hint && (
          <p id={hint.id} className={styles.hint}>
            {hint.words}
          </p>
        )}
        {detail && (
          <div className={styles.fold}>
            <ExpandButton
              label={t('common.details')}
              isExpanded={isOpen}
              controls={words}
              onPress={() => setIsOpen((open) => !open)}
            />
          </div>
        )}
        {isOpen && detail && (
          <p id={words} className={styles.detail} lang="en">
            {detail}
          </p>
        )}
      </div>
      {children && <div className={styles.actions}>{children}</div>}
    </div>
  );
}

/** One of the ways on; the main one stands out. */
export function FailureAction({
  isMain = false,
  isBusy = false,
  describedBy,
  onPress,
  children,
}: {
  isMain?: boolean;
  isBusy?: boolean;
  describedBy?: string | undefined;
  onPress: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      className={transcript.errorAction}
      data-primary={isMain || undefined}
      aria-describedby={describedBy}
      disabled={isBusy}
      onClick={onPress}
    >
      {children}
    </button>
  );
}
