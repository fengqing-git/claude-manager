import { ChevronRight, CornerDownRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM, ICON_XS } from '../kit/icons';
import type { RequestItem } from '../PermissionCard';
import { TabActivityMark } from '../TabActivityMark';
import { useTabActivity } from '../tabActivity';
import styles from './SessionCard.module.css';
import { parseStartRequest } from './subSessionModel';
import { useStartRecord } from './subSessionStore';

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

function ChildState({ child, title }: { child: string; title: string }) {
  const { t } = useTranslation();
  const activity = useTabActivity(child);
  const isOpen = useTerminalStore((state) => state.tabs[child] !== undefined);
  if (!isOpen) return <span className={styles.closed}>{t('subSession.record.closed')}</span>;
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

/** The line a start card leaves: started (with the sub-session's state), skipped, or refused. */
export function SessionRecord({ tabId, item }: { tabId: string; item: RequestItem }) {
  const { t } = useTranslation();
  const record = useStartRecord(tabId, item.id);
  if (item.state !== 'allowed' && item.state !== 'denied') return null;
  const title = parseStartRequest(item.input)?.title ?? '';
  const state = item.state === 'allowed' ? 'started' : record?.refusal ? 'refused' : 'skipped';
  const refusal = record?.refusal;
  return (
    <div className={styles.record} data-state={state}>
      <CornerDownRight {...ICON_SM} />
      <p className={styles.recordText}>
        {named(t(`subSession.record.${state}`, { title: SLOT }), title)}
        {refusal && <span> · {t(`subSession.record.reason.${refusal}`)}</span>}
      </p>
      {state === 'started' && record?.child && (
        <span className={styles.recordEnd}>
          <ChildState child={record.child} title={title} />
        </span>
      )}
    </div>
  );
}
