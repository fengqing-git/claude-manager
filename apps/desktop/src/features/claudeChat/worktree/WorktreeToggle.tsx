import { Check, GitBranch } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { Checkbox } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_SM } from '../kit/icons';
import styles from '../PromptFooter.module.css';
import { WorktreeOptions } from './WorktreeOptions';
import { setWorktreeSwitch } from './worktreeActions';
import type { RepoInfo, RepoState } from './worktreeModel';
import { type TabWorktrees, useTabWorktrees } from './worktreeStore';

/** Git answering later than this, as on a slow shared folder, is said quietly. */
const READING_SHOWN_MS = 1500;

const NOT_READY = {
  not_repository: 'chat.worktree.start.notRepository',
  no_commits: 'chat.worktree.start.noCommits',
  no_git: 'chat.worktree.start.noGit',
} as const satisfies Record<Exclude<RepoState, 'ready'>, string>;

/** Why there can be no worktree here; null while there can, and while git has yet to answer. */
export function whyUnavailable(repo: RepoInfo | null, repoState: TabWorktrees['repoState']) {
  if (repo === null) return repoState === 'failed' ? 'chat.worktree.start.unavailable' : null;
  return repo.state === 'ready' ? null : NOT_READY[repo.state];
}

/** True once `isOn` has held for `delayMs`, so an answer that comes quickly never flashes a note. */
function useHeldFor(isOn: boolean, delayMs: number): boolean {
  const [isHeld, setIsHeld] = useState(false);
  useEffect(() => {
    setIsHeld(false);
    if (!isOn) return;
    const timer = window.setTimeout(() => setIsHeld(true), delayMs);
    return () => window.clearTimeout(timer);
  }, [isOn, delayMs]);
  return isOn && isHeld;
}

/**
 * Whether a new conversation gets a worktree of its own, in the row under the message box. While
 * it is on, the worktree's settings open beside it; where git says there can be none, it reads
 * off and says why.
 */
export function WorktreeToggle({
  tabId,
  isOpen,
  onOpenChange,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const { repo, repoState, isOn, nameFocus } = useTabWorktrees(tabId);
  const [isTouched, setIsTouched] = useState(false);
  const opensOptions = useRef(false);
  const seenFocus = useRef(nameFocus);
  const control = useRef<HTMLSpanElement>(null);
  const reasonId = useId();

  const isReady = repo?.state === 'ready';
  const isPending = repo === null && repoState !== 'failed';
  // Unavailable, it reads off; while git has yet to answer it shows what is remembered.
  const isShownOn = isOn && (isReady || isPending);
  const reason = whyUnavailable(repo, repoState);
  // A slow folder: git is asked again by itself, so there is nothing to do but wait.
  const isReading = useHeldFor(isPending, READING_SHOWN_MS);
  const tip = reason
    ? t(reason)
    : isReading
      ? t('chat.worktree.start.reading')
      : t('chat.worktree.start.switchHint');

  // The person turned it on: what the worktree is called comes next.
  useEffect(() => {
    if (!opensOptions.current) return;
    opensOptions.current = false;
    if (isShownOn) onOpenChange(true);
  }, [isShownOn, onOpenChange]);

  // A send was refused over the name: the settings open on it and say why.
  useEffect(() => {
    if (nameFocus === seenFocus.current) return;
    seenFocus.current = nameFocus;
    setIsTouched(true);
    onOpenChange(true);
  }, [nameFocus, onOpenChange]);

  // Turned off with its settings open: they must not come back by themselves later.
  useEffect(() => {
    if (isOpen && !isShownOn) onOpenChange(false);
  }, [isOpen, isShownOn, onOpenChange]);

  const toggle = (isSelected: boolean) => {
    opensOptions.current = isSelected;
    setIsTouched(false);
    setWorktreeSwitch(tabId, isSelected);
  };

  return (
    <span ref={control} className={styles.worktree}>
      {/* The pointer gets the title: the checkbox's own input, hidden, never hears it. */}
      <span className={styles.checkHolder} title={tip}>
        <ChatTooltip content={tip}>
          <Checkbox
            className={styles.check}
            isSelected={isShownOn}
            isReadOnly={!isReady}
            onChange={toggle}
            aria-describedby={reason ? reasonId : undefined}
          >
            {({ isSelected }) => (
              <>
                {isReading ? (
                  <Spinner size="small" className={styles.checkSpinner} />
                ) : (
                  <span className={styles.checkBox} aria-hidden="true">
                    {isSelected && <Check strokeWidth={3} />}
                  </span>
                )}
                <GitBranch {...ICON_SM} className={styles.checkMark} />
                <span className={styles.checkLabel}>{t('chat.worktree.start.switch')}</span>
              </>
            )}
          </Checkbox>
        </ChatTooltip>
      </span>
      {reason && (
        <span id={reasonId} className="visually-hidden">
          {t(reason)}
        </span>
      )}
      {isReading && (
        <span role="status" className="visually-hidden">
          {t('chat.worktree.start.reading')}
        </span>
      )}
      {isShownOn && (
        <WorktreeOptions
          tabId={tabId}
          isOpen={isOpen}
          onOpenChange={onOpenChange}
          anchor={control}
          isTouched={isTouched}
          onTouch={() => setIsTouched(true)}
        />
      )}
    </span>
  );
}
