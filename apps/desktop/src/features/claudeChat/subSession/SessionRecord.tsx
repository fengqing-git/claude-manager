import { ChevronRight, CornerDownRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM, ICON_XS } from '../kit/icons';
import type { RequestItem } from '../PermissionCard';
import { TabActivityMark } from '../TabActivityMark';
import { useTabActivity } from '../tabActivity';
import styles from './SessionCard.module.css';
import { sessionTabOf } from './subSessionIds';
import { startAskOf } from './subSessionModel';
import { useIsAdopting, useSubSessionStore } from './subSessionStore';

/** Stands where a name goes while its sentence is translated. No translation contains it. */
const SLOT = '\uE000';

function named(phrase: string, name: string): ReactNode {
  const at = phrase.indexOf(SLOT);
  if (at < 0) return phrase;
  return (
    <>
      {phrase.slice(0, at)}
      <span className={styles.recordName}>{name}</span>
      {phrase.slice(at + SLOT.length)}
    </>
  );
}

/** Shows a sub-session, unfolding the list down to it. */
export function openSubSession(tabId: string): void {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab) return;
  for (let parent = tab.parent; parent; parent = terminal.tabs[parent]?.parent) {
    terminal.setCollapsed(parent, false);
  }
  terminal.activateTab(tab.slot, tabId);
}

/** The open tab of the account in `slot` that holds `session`, as the stores now say. */
function useSessionTab(slot: number | undefined, session: string | null): string | null {
  const find = () => (slot === undefined || session === null ? null : sessionTabOf(slot, session));
  // Each store's change may move it: a tab opened or closed, a session said, a link kept.
  useTerminalStore(find);
  useChatStore(find);
  useSubSessionStore(find);
  return find();
}

function ChildState({ child, title }: { child: string; title: string }) {
  const { t } = useTranslation();
  const activity = useTabActivity(child);
  return (
    <>
      {activity && <TabActivityMark activity={activity} />}
      <ChatButton
        size="small"
        variant="ghost"
        aria-label={t('subSession.record.openLabel', { title })}
        onPress={() => openSubSession(child)}
      >
        {t('subSession.record.open')}
        <ChevronRight {...ICON_XS} />
      </ChatButton>
    </>
  );
}

/** How a started sub-session stands: its tab, closed, or nothing while its tab is opening. */
function StartedEnd({ tabId, session, title }: { tabId: string; session: string; title: string }) {
  const { t } = useTranslation();
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const child = useSessionTab(slot, session);
  const isOpening = useIsAdopting(session);
  if (child) {
    return (
      <span className={styles.recordEnd}>
        <ChildState child={child} title={title} />
      </span>
    );
  }
  if (isOpening) return null;
  return (
    <span className={styles.recordEnd}>
      <span className={styles.closed}>{t('subSession.record.closed')}</span>
    </span>
  );
}

/** The line a start card leaves: started (with the sub-session's state), skipped, or refused. */
export function SessionRecord({ tabId, item }: { tabId: string; item: RequestItem }) {
  const { t } = useTranslation();
  if (item.state !== 'allowed' && item.state !== 'denied') return null;
  const ask = startAskOf(item.input);
  const title = ask?.title ?? '';
  const state = item.state === 'allowed' ? 'started' : ask?.refusal ? 'refused' : 'skipped';
  const reason = ask?.refusal === 'unknown' ? null : ask?.refusal;
  const why = reason ? t(`subSession.record.reason.${reason}`, { limit: ask?.limit }) : null;
  return (
    <div className={styles.record} data-state={state}>
      <CornerDownRight {...ICON_SM} />
      <p className={styles.recordText}>
        {named(t(`subSession.record.${state}`, { title: SLOT }), title)}
        {why && <span> · {why}</span>}
      </p>
      {state === 'started' && ask?.session && (
        <StartedEnd tabId={tabId} session={ask.session} title={title} />
      )}
    </div>
  );
}
