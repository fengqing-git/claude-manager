import { type ReactNode, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { TextField } from '@/ui/TextField';
import { charLength, MAX_GOAL_TITLE_CHARS } from '../../lineup/model/limits';
import { mayMove } from '../../motion/motion';
import { TalkButton } from '../../ui/TalkButton';
import styles from './NewGoalCard.module.css';
import { setDraft, takeFocus, useReplies } from './useReplies';

/** A goal's title as the daemon keeps it: one line, each run of spaces one space. */
export function goalTitleOf(text: string): string {
  return text.replace(/[\s\p{Cc}]+/gu, ' ').trim();
}

/** Why `text` can't be a goal's title, if it can't. */
export function goalTitleProblem(text: string): 'empty' | 'long' | null {
  const title = goalTitleOf(text);
  if (title === '') return 'empty';
  return charLength(title) > MAX_GOAL_TITLE_CHARS ? 'long' : null;
}

/**
 * A goal's new name, typed where its title stood: Return saves, Escape puts the title back. A name
 * too long is said at once, an empty one once saving is tried. What is typed stays while the tray
 * is out of sight, as a reply does.
 */
export function GoalRename({
  card,
  title,
  isSaving,
  onSave,
  onCancel,
  children,
}: {
  card: string;
  title: string;
  isSaving: boolean;
  /** A name that can be saved, as it is to be kept. */
  onSave: (title: string) => void;
  onCancel: () => void;
  /** What stays between the field and its buttons. */
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const value = useReplies((state) => state.drafts[card]) ?? title;
  const [isTried, setIsTried] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const foot = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!takeFocus(card)) return;
    input.current?.focus({ preventScroll: true });
    input.current?.select();
    // Opened low in the tray, the buttons would be out of sight.
    foot.current?.scrollIntoView?.({ block: 'nearest', behavior: mayMove() ? 'smooth' : 'auto' });
  }, [card]);
  const problem = goalTitleProblem(value);
  const shown = problem === 'empty' && !isTried ? null : problem;
  const message =
    shown === 'long'
      ? t('crewLineup.name.long', { max: MAX_GOAL_TITLE_CHARS })
      : shown === 'empty'
        ? t('crewLineup.name.empty')
        : undefined;
  const save = () => {
    setIsTried(true);
    if (problem === null && !isSaving) onSave(goalTitleOf(value));
  };
  return (
    <>
      <div className={styles.body}>
        <TextField
          className={styles.field}
          aria-label={t('crewRail.tray.renameLabel')}
          value={value}
          onChange={(text) => setDraft(card, text)}
          onKeyDown={(event) => {
            if (isComposing(event)) return;
            if (event.key === 'Escape') {
              event.preventDefault();
              onCancel();
            } else if (event.key === 'Enter') {
              event.preventDefault();
              save();
            }
          }}
          errorMessage={message}
          isInvalid={message !== undefined}
          inputRef={input}
        />
        {children}
      </div>
      <div ref={foot} className={styles.foot}>
        <TalkButton size="small" onPress={onCancel}>
          {t('common.cancel')}
        </TalkButton>
        <TalkButton size="small" variant="primary" isPending={isSaving} onPress={save}>
          {t('common.save')}
        </TalkButton>
      </div>
    </>
  );
}
