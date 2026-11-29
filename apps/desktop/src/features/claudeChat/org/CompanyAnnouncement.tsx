import { ChevronDown, Megaphone } from 'lucide-react';
import { type RefObject, useId, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '../chatStore';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { useHoldFollowing } from '../transcript/holdFollowing';
import styles from './CompanyAnnouncement.module.css';
import type { CompanyAnnouncements } from './companyAnnouncements';

/**
 * What the terminal shows under its logo from the settings' `companyAnnouncements`: on a new
 * conversation's first page and atop its transcript, for the person alone (Claude never sees it).
 * Plain text, line breaks kept; a long one shows its start until asked for in full.
 */
export function CompanyAnnouncement({
  tabId,
  level = 4,
  className,
}: {
  tabId: string;
  /** Its heading's level where it stands. */
  level?: 3 | 4;
  className?: string;
}) {
  const announcements = useChatStore((state) => state.chats[tabId]?.companyAnnouncements ?? null);
  return announcements ? (
    <AnnouncementCard announcements={announcements} level={level} className={className} />
  ) : null;
}

/**
 * Whether the folded text runs past what it shows. Measured only while folded: open, it keeps the
 * last word, so the button that folds it again stays where the keyboard left it.
 */
function useIsCut(body: RefObject<HTMLElement | null>, content: unknown, isOpen: boolean) {
  const [isCut, setIsCut] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `content` is what changes its height.
  useLayoutEffect(() => {
    const element = body.current;
    if (!element || isOpen) return;
    const measure = () => setIsCut(element.scrollHeight > element.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [body, content, isOpen]);
  return isCut;
}

function AnnouncementCard({
  announcements,
  level,
  className,
}: {
  announcements: CompanyAnnouncements;
  level: 3 | 4;
  className?: string;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const panelId = useId();
  const body = useRef<HTMLDivElement>(null);
  const holdFollowing = useHoldFollowing();
  // What was opened; new words from the settings start folded and are measured afresh.
  const [openFor, setOpenFor] = useState<CompanyAnnouncements | null>(null);
  const isOpen = openFor === announcements;
  const isCut = useIsCut(body, announcements, isOpen);
  const canFold = isOpen || isCut;
  const Heading = level === 3 ? 'h3' : 'h4';
  return (
    <section
      className={className ? `${styles.card} ${className}` : styles.card}
      aria-labelledby={titleId}
    >
      <div className={styles.head}>
        <Megaphone {...ICON_SM} className={styles.icon} />
        <Heading id={titleId} className={styles.title}>
          {announcements.isFromOrganization
            ? t('chat.org.announcement.fromOrganization')
            : t('chat.org.announcement.title')}
        </Heading>
      </div>
      <div
        id={panelId}
        ref={body}
        className={styles.body}
        data-clamped={!isOpen || undefined}
        data-cut={(isCut && !isOpen) || undefined}
      >
        {announcements.texts.map((text) => (
          <p key={text} className={styles.text} dir="auto">
            {text}
          </p>
        ))}
      </div>
      {canFold && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={isOpen}
          aria-controls={panelId}
          onClick={() => {
            // Opened to be read: the conversation stays where the person is reading.
            if (!isOpen) holdFollowing();
            setOpenFor(isOpen ? null : announcements);
          }}
        >
          {isOpen ? t('chat.org.announcement.showLess') : t('chat.org.announcement.showAll')}
          <ChevronDown {...ICON_XS} className={styles.chevron} data-open={isOpen || undefined} />
        </button>
      )}
    </section>
  );
}
