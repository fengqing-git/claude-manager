import { ChevronRight } from 'lucide-react';
import { useId } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { ClaudeEngine } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import styles from './EngineWays.module.css';
import { ENGINE_GLYPHS } from './engineGlyphs';

/** One way for a conversation to get a sign-in to work with. */
export interface EngineWay {
  /** Whose glyph stands for it. */
  engine: ClaudeEngine;
  name: string;
  detail: string;
  isBusy: boolean;
  onPress: () => void;
}

function Way({ way, isRow, isPrimary }: { way: EngineWay; isRow: boolean; isPrimary: boolean }) {
  const detailId = useId();
  const Glyph = ENGINE_GLYPHS[way.engine];
  return (
    <AriaButton
      className={styles.way}
      data-primary={isPrimary || undefined}
      autoFocus={isPrimary}
      isPending={way.isBusy}
      onPress={way.onPress}
      aria-label={way.name}
      aria-describedby={detailId}
    >
      <span className={styles.icon} aria-hidden="true">
        {way.isBusy ? <Spinner size="small" /> : <Glyph />}
      </span>
      <span className={styles.name}>{way.name}</span>
      <span id={detailId} className={styles.detail}>
        {way.detail}
      </span>
      {isRow && <ChevronRight className={styles.chevron} aria-hidden="true" />}
    </AriaButton>
  );
}

/**
 * The ways to a sign-in, as large choices: side by side where none comes before another. Where
 * the first is the one to take (`isRanked`) they stand under one another, and it alone wears the
 * accent and has the focus as they come up.
 */
export function EngineWays({
  ways,
  isRanked = false,
}: {
  ways: readonly EngineWay[];
  isRanked?: boolean;
}) {
  const { t } = useTranslation();
  return (
    // biome-ignore lint/a11y/useSemanticElements: ways to go on, not a form's fields.
    <div
      role="group"
      aria-label={t('engine.need.ways')}
      className={styles.ways}
      data-ranked={isRanked || undefined}
    >
      {ways.map((way, index) => (
        <Way key={way.engine} way={way} isRow={isRanked} isPrimary={isRanked && index === 0} />
      ))}
    </div>
  );
}
