import type { TFunction } from 'i18next';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import styles from './CloseWorktreeDialog.module.css';
import { answerClose, type CloseAsk, useCloseAsk } from './worktreeClose';

/** What the worktree still holds, in words; null when nothing could be counted. */
function workOf(ask: Pick<CloseAsk, 'changes' | 'ahead'>, t: TFunction): string | null {
  const changes =
    ask.changes !== null && ask.changes > 0
      ? t('chat.worktree.work.changes', { count: ask.changes })
      : null;
  const commits =
    ask.ahead !== null && ask.ahead > 0
      ? t('chat.worktree.work.commits', { count: ask.ahead })
      : null;
  return changes && commits
    ? t('chat.worktree.work.both', { changes, commits })
    : (changes ?? commits);
}

/**
 * Asked when a tab closes while its worktree holds work: keep it, or remove it. Keeping is the
 * default; removing asks once more in the same dialog and says what goes. One per account: the
 * tabs that have to ask queue up behind it. On a slow folder it asks while git still counts, and
 * what git finds comes into the same question.
 */
export function CloseWorktreeDialog({ slot }: { slot: number }) {
  const { t } = useTranslation();
  const ask = useCloseAsk(slot);
  const asked = ask?.tabId ?? null;
  // What was asked last stays on screen while the dialog leaves.
  const [shown, setShown] = useState(ask);
  const [answering, setAnswering] = useState(asked);
  const [isRemoving, setIsRemoving] = useState(false);
  if (asked !== answering) {
    setAnswering(asked);
    if (ask) {
      setShown(ask);
      setIsRemoving(false);
    }
  } else if (ask && ask !== shown) {
    setShown(ask);
  }
  if (!shown) return null;

  const { name, branch } = shown;
  const work = workOf(shown, t);
  // Only the branch Claude Code made for the worktree goes with it.
  const ownBranch = branch !== null && branch === `worktree-${name}` ? branch : null;
  // A question already answered takes no second answer while its dialog leaves.
  const answer = (choice: 'keep' | 'remove' | 'cancel') => {
    if (ask) answerClose(ask.tabId, choice);
  };
  // One question takes another's place in the same dialog: its words come in anew.
  const scene = `${shown.tabId}/${isRemoving ? 'remove' : 'close'}`;

  return (
    <AlertDialog
      isOpen={ask !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) answer('cancel');
      }}
      title={
        <span key={scene} className={styles.fresh}>
          {isRemoving
            ? t('chat.worktree.list.removeTitle', { name })
            : t('chat.worktree.close.title', { name })}
        </span>
      }
      actions={() =>
        isRemoving ? (
          <>
            <Button key="back" autoFocus onPress={() => setIsRemoving(false)}>
              {t('common.back')}
            </Button>
            <Button key="confirm" variant="destructive" onPress={() => answer('remove')}>
              {t('chat.worktree.close.removeConfirm')}
            </Button>
          </>
        ) : (
          <>
            <Button
              key="remove"
              tone="danger"
              className={styles.apart}
              onPress={() => setIsRemoving(true)}
            >
              {t('chat.worktree.list.remove')}
            </Button>
            <Button key="cancel" onPress={() => answer('cancel')}>
              {t('common.cancel')}
            </Button>
            <Button key="keep" variant="primary" autoFocus onPress={() => answer('keep')}>
              {t('chat.worktree.close.keep')}
            </Button>
          </>
        )
      }
    >
      {/* Read out when the question changes: the focus then only moves to a button. */}
      <div aria-live="polite">
        <div key={scene} className={styles.words}>
          {isRemoving ? (
            <p>
              {ownBranch
                ? t('chat.worktree.close.removeBody', {
                    work: work ?? t('chat.worktree.work.unknown'),
                    branch: ownBranch,
                  })
                : t('chat.worktree.close.removeBodyNoBranch', {
                    work: work ?? t('chat.worktree.work.unknown'),
                  })}
            </p>
          ) : (
            <>
              {shown.isChecking ? (
                <p className={styles.checking}>
                  <Spinner size="small" />
                  {t('chat.worktree.close.checking')}
                </p>
              ) : (
                <p key="found" className={styles.found}>
                  {work
                    ? t('chat.worktree.close.body', { work })
                    : t('chat.worktree.close.bodyUnknown')}
                </p>
              )}
              <p>{t('chat.worktree.close.keepHint')}</p>
            </>
          )}
        </div>
      </div>
    </AlertDialog>
  );
}
