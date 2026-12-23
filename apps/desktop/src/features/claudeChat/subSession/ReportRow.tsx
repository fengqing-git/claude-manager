import { ChevronRight, CornerDownLeft } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import type { FileTarget } from '../fileLinks';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { Markdown } from '../Markdown';
import styles from './SessionCard.module.css';
import { openSubSession } from './SessionRecord';
import { useConversationTitle } from './subSessionActions';
import { ownTabsOf } from './subSessionIds';
import { REPORT_HEAD } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';

/** Lines past this fold away until the person asks for the rest. */
const FOLDED_LINES = 6;
const MAX_LINKS = 4;

/** Whether a message reads as a report passed on from sub-sessions. */
export function isReport(text: string): boolean {
  return text.startsWith(REPORT_HEAD);
}

/**
 * The ids a report names in its own words, not in a reply it quotes (which a sub-session wrote):
 * the sessions they were started under, as Claude knows them.
 */
export function namedIds(text: string): string[] {
  const own = text
    .split('\n')
    .filter((line) => !line.startsWith('>'))
    .join('\n');
  const ids = [...own.matchAll(/\(id ([\w-]{1,64})\)/g)].flatMap((match) => match[1] ?? []);
  return [...new Set(ids)];
}

/** The conversation's own sub-sessions a report names, as tabs still open. */
function useNamedTabs(tabId: string, text: string): string[] {
  const ids = useMemo(() => namedIds(text), [text]);
  const find = () => ownTabsOf(tabId, ids).slice(0, MAX_LINKS);
  // Each store's change may move one: a tab opened or closed, a session said, a link kept.
  useTerminalStore(useShallow(find));
  useChatStore(useShallow(find));
  return useSubSessionStore(useShallow(find));
}

function NamedTab({ id }: { id: string }) {
  const { t } = useTranslation();
  const title = useConversationTitle(id);
  return (
    <ChatButton
      size="small"
      variant="ghost"
      aria-label={t('subSession.report.open', { title })}
      onPress={() => openSubSession(id)}
    >
      <span className={styles.linkName}>{title}</span>
      <ChevronRight {...ICON_XS} />
    </ChatButton>
  );
}

/**
 * A report from sub-sessions, as the parent conversation got it: quiet, its quoted replies drawn
 * as the conversation draws text, folded when long.
 */
export function ReportRow({
  tabId,
  itemId,
  text,
  onLink,
  onPath,
}: {
  /** The conversation the report is in: only its own sub-sessions get a way there. */
  tabId: string;
  itemId: string;
  text: string;
  onLink: (url: string) => void;
  onPath?: (target: FileTarget) => void;
}) {
  const { t } = useTranslation();
  const body = (text.startsWith(REPORT_HEAD) ? text.slice(REPORT_HEAD.length) : text).trim();
  const isLong = body.split('\n').length > FOLDED_LINES || body.length > 600;
  const [isOpen, setIsOpen] = useState(false);
  const named = useNamedTabs(tabId, body);
  return (
    <div className={styles.report} data-item-id={itemId}>
      <div className={styles.reportHead}>
        <CornerDownLeft {...ICON_SM} />
        <span className={styles.reportTitle}>{t('subSession.report.title')}</span>
        <span className={styles.reportLinks}>
          {named.map((id) => (
            <NamedTab key={id} id={id} />
          ))}
        </span>
      </div>
      <div className={styles.reportBody} data-folded={(isLong && !isOpen) || undefined}>
        <Markdown text={body} onLink={onLink} onPath={onPath} />
      </div>
      {isLong && (
        <div className={styles.reportFoot}>
          <ChatButton
            size="small"
            variant="ghost"
            aria-expanded={isOpen}
            onPress={() => setIsOpen((open) => !open)}
          >
            {t(isOpen ? 'subSession.report.hide' : 'subSession.report.show')}
          </ChatButton>
        </div>
      )}
    </div>
  );
}
