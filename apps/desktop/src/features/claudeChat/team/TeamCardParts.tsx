import { Check, Copy, FileDiff, GitBranch } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { ChatIconButton } from '../kit/ChatButton';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { Markdown } from '../Markdown';
import { Caret } from '../tasks/TaskCard';
import styles from './TeamTaskCard.module.css';

const COPIED_MS = 1600;
const LONG_REPORT_CHARS = 520;
const LONG_REPORT_LINES = 9;

/** The branch to review and how much changed on it. */
export function JobFacts({ branch, changedFiles }: { branch: string; changedFiles?: number }) {
  const { t } = useTranslation();
  const host = useHost();
  const [isCopied, setIsCopied] = useState(false);
  useEffect(() => {
    if (!isCopied) return;
    const timer = window.setTimeout(() => setIsCopied(false), COPIED_MS);
    return () => window.clearTimeout(timer);
  }, [isCopied]);
  if (!branch && changedFiles === undefined) return null;
  return (
    <div className={styles.facts}>
      {branch && (
        <span className={styles.fact}>
          <GitBranch {...ICON_XS} />
          <span className="visually-hidden">{t('team.card.branch')}</span>
          <code className={styles.branch}>{branch}</code>
          <ChatIconButton
            label={isCopied ? t('common.copied') : t('common.copy')}
            size="small"
            isMuted
            icon={isCopied ? <Check {...ICON_SM} /> : <Copy {...ICON_SM} />}
            onPress={() => {
              void host.copyText(branch);
              setIsCopied(true);
            }}
          />
        </span>
      )}
      {changedFiles !== undefined && (
        <span className={styles.fact}>
          <FileDiff {...ICON_XS} />
          {t('team.card.changedFiles', { count: changedFiles })}
        </span>
      )}
    </div>
  );
}

/** The helper's report; a long one opens on request so the conversation stays readable. */
export function JobReport({ summary }: { summary: string }) {
  const { t } = useTranslation();
  const host = useHost();
  const panel = useId();
  const isLong =
    summary.length > LONG_REPORT_CHARS || summary.split('\n').length > LONG_REPORT_LINES;
  const [isOpen, setIsOpen] = useState(false);
  const isClamped = isLong && !isOpen;
  return (
    <section className={styles.report} aria-label={t('team.card.report')}>
      <div id={panel} className={styles.reportText} data-clamped={isClamped || undefined}>
        <Markdown
          text={summary}
          onLink={(url) => void host.openExternal(url)}
          onCopy={(text) => void host.copyText(text)}
        />
      </div>
      {isLong && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={isOpen}
          aria-controls={panel}
          onClick={() => setIsOpen((open) => !open)}
        >
          {isOpen ? t('team.card.hideReport') : t('team.card.showReport')}
        </button>
      )}
    </section>
  );
}

/** What the leader asked for, word for word, folded away until wanted. */
export function TaskBrief({ task }: { task: string }) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  const [hasOpened, setHasOpened] = useState(false);
  if (!task.trim()) return null;
  return (
    <div className={styles.brief} data-open={isOpen || undefined}>
      <button
        type="button"
        className={styles.briefHead}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => {
          setHasOpened(true);
          setIsOpen((open) => !open);
        }}
      >
        <Caret isOpen={isOpen} />
        {t('team.card.task')}
      </button>
      <div id={panel} className={styles.fold} inert={!isOpen}>
        <div className={styles.foldInner}>
          {hasOpened && <pre className={styles.code}>{task}</pre>}
        </div>
      </div>
    </div>
  );
}
