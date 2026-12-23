import { Monitor, Puzzle, Smartphone, UserRound } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { TabActivityMark } from '@/features/claudeChat/TabActivityMark';
import type { TabActivity } from '@/features/claudeChat/tabActivity';
import { quotedIn, usePluginNames } from '@/features/plugins/pluginNames';
import type { InstanceView, PluginActor } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Spinner } from '@/ui/Spinner';
import { ageOf } from './relativeAge';
import styles from './SidebarRow.module.css';
import { findMatch } from './sidebarFilter';

/** Where a row's menu opens: at the pointer, or under its "more" button. */
export interface MenuPoint {
  x: number;
  y: number;
}

/** What a row's leading mark says, most pressing first. */
export type RowStatus = 'starting' | 'failed' | TabActivity | 'live' | 'ended' | null;

/** A conversation's one mark; nothing for one no tab holds. `title` says it to the pointer. */
export function StatusMark({ status, title }: { status: RowStatus; title?: string }) {
  return (
    <span className={styles.status} title={title} aria-hidden="true">
      {status === 'starting' ? (
        <Spinner size="small" />
      ) : status === 'failed' ? (
        <span className={styles.failed} />
      ) : status === 'live' ? (
        <span className={styles.live} />
      ) : status === 'ended' ? (
        <span className={styles.ended} />
      ) : status ? (
        <TabActivityMark activity={status} />
      ) : null}
    </span>
  );
}

/** The title with what was searched for marked. */
export function Marked({ text, query }: { text: string; query: string }) {
  const found = findMatch(text, query);
  if (!found) return text;
  return (
    <>
      {text.slice(0, found.start)}
      <mark>{text.slice(found.start, found.end)}</mark>
      {text.slice(found.end)}
    </>
  );
}

/** How long ago, as short as the row has room for; the full time in its tooltip. */
export function Age({ time, now }: { time: number; now: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { unit, count } = ageOf(time, now);
  return (
    <time
      className={styles.age}
      dateTime={new Date(time).toISOString()}
      title={format.dateTime(time)}
      aria-hidden="true"
    >
      {t(`sidebar.age.${unit}`, { count })}
    </time>
  );
}

/** Who started a conversation, when another account, this computer, a phone or a plugin did. */
export type Origin =
  | { kind: 'computer' }
  | { kind: 'phone' }
  | { kind: 'plugin'; plugin: PluginActor }
  | { kind: 'account'; view: InstanceView | null };

/** The short name of whoever started it, for its badge. */
export function useOriginWords(): (origin: Origin) => string {
  const { t } = useTranslation();
  const nameOf = usePluginNames();
  return (origin) => {
    if (origin.kind === 'computer') {
      return t(
        isWindows() ? 'chat.history.origin.windows.computer' : 'chat.history.origin.computer',
      );
    }
    if (origin.kind === 'phone') return t('sidebar.row.phone');
    if (origin.kind === 'plugin') return nameOf(origin.plugin);
    return origin.view?.instance.name ?? t('chat.history.origin.otherAccount');
  };
}

/** Who started it, as a phrase: 「來自 手機」, or 「插件「名字」開的」 for one a plugin opened. */
export function useOriginText(): (origin: Origin) => string {
  const { t } = useTranslation();
  const words = useOriginWords();
  return (origin) => {
    if (origin.kind !== 'plugin') return t('sidebar.row.startedBy', { place: words(origin) });
    const name = words(origin);
    return t('sidebar.row.pluginOpened', {
      name: quotedIn(t('sidebar.row.pluginOpened', { name: '' }), name),
    });
  };
}

const GLYPHS = {
  computer: <Monitor />,
  phone: <Smartphone />,
  plugin: <Puzzle />,
  account: <UserRound />,
} as const;

/** The face of whoever started it, and their name where the list has room. */
export function OriginBadge({ origin }: { origin: Origin }) {
  const name = useOriginWords()(origin);
  const text = useOriginText()(origin);
  return (
    <span
      className={styles.origin}
      title={origin.kind === 'plugin' ? text : name}
      aria-hidden="true"
      data-origin={origin.kind}
    >
      {origin.kind === 'account' && origin.view ? (
        <AccountAvatar instance={origin.view.instance} size="tiny" />
      ) : (
        <span className={styles.glyph}>{GLYPHS[origin.kind]}</span>
      )}
      <span className={styles.originName}>{name}</span>
    </span>
  );
}
