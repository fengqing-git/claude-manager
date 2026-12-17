import { ScreenShare, Unplug } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { PluginGrant } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { namesOf, peerInQuotes } from './grantText';
import styles from './SessionBar.module.css';
import { SessionClock } from './SessionClock';

/** Stands in a sentence for the name, which is drawn apart and never read as part of it. */
const NAME = '\u{e000}';

/** What the bar says of a session that is `active`. */
export type ShownSession = Pick<
  PluginGrant,
  'id' | 'name' | 'peerLabel' | 'connected' | 'requestedAt' | 'allowedAt' | 'startedAt'
>;

export interface SessionBarProps {
  grant: ShownSession;
  isEnding: boolean;
  onEnd: () => void;
  /** In place of the window's title bar, which moves the window. */
  isTitleBar?: boolean;
  /** `strip`: at the window's very top, edge to edge and as high as its place there. */
  look?: 'bar' | 'strip';
  className?: string;
}

/**
 * Someone else operates this computer: who, through which plugin, for how long, and 「斷開」,
 * which ends it at once. Every window of the app draws it at its top, so it needs nothing but
 * the app's words: neither the query cache nor the router.
 */
export function SessionBar({
  grant,
  isEnding,
  onEnd,
  isTitleBar = false,
  look = 'bar',
  className,
}: SessionBarProps) {
  const { t } = useTranslation();
  const peer = peerInQuotes(grant);
  const { plugin } = namesOf(grant);
  const key = grant.connected ? 'grants.bar.active' : 'grants.bar.away';
  const [before = '', after = ''] = t(key, { peer: NAME }).split(NAME);
  const source = t('grants.bar.source', { plugin });
  const drag = { 'data-tauri-drag-region': isTitleBar || undefined };
  return (
    <section
      className={classNames(styles.bar, className)}
      data-look={look}
      aria-label={t('grants.bar.label')}
      {...drag}
    >
      <span className={styles.icon} aria-hidden="true">
        {grant.connected ? <ScreenShare /> : <Unplug />}
      </span>
      <p className={styles.words} role="alert" {...drag}>
        <span className={styles.what} title={t(key, { peer })} {...drag}>
          {before}
          <bdi className={styles.peer}>{peer}</bdi>
          {after}
        </span>
        <span className={styles.source} title={source} {...drag}>
          {source}
        </span>
      </p>
      <SessionClock
        since={grant.startedAt ?? grant.allowedAt ?? grant.requestedAt}
        isDragRegion={isTitleBar}
        className={styles.clock}
      />
      <Button
        size={look === 'strip' ? 'small' : undefined}
        className={styles.end}
        isPending={isEnding}
        onPress={onEnd}
      >
        {isEnding ? t('grants.bar.ending') : t('grants.bar.end')}
      </Button>
    </section>
  );
}
