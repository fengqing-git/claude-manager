import { Box, CircleCheck, Folder, Folders, Lock, Share2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import styles from './PickerFooter.module.css';

export type NoteTone = 'share' | 'shared' | 'readOnly' | 'linux' | 'limit';

export interface FooterNote {
  tone: NoteTone;
  text: string;
  /** A Linux folder's path, the one place the picker shows a path. */
  path?: string;
}

export interface FooterProblem {
  tone: 'warn' | 'danger';
  title: string;
  hint: string;
  action?: { label: string; onPress(): void };
}

export interface PickerFooterProps {
  /** The folder the accept button chooses, or how many. */
  chosenName: string;
  chosenCount: number;
  isLinux: boolean;
  note: FooterNote | null;
  noteId: string;
  acceptText: string;
  isAcceptDisabled: boolean;
  isAccepting: boolean;
  isCancelDisabled: boolean;
  problem: FooterProblem | null;
  onAccept(): void;
  onCancel(): void;
  onDismissProblem(): void;
}

const NOTE_ICONS = {
  share: <Share2 />,
  shared: <CircleCheck />,
  readOnly: <Lock />,
  linux: <Box />,
  limit: <Folders />,
};

/** What will be chosen and what choosing it means, with the dialog's two buttons. */
export function PickerFooter({
  chosenName,
  chosenCount,
  isLinux,
  note,
  noteId,
  acceptText,
  isAcceptDisabled,
  isAccepting,
  isCancelDisabled,
  problem,
  onAccept,
  onCancel,
  onDismissProblem,
}: PickerFooterProps) {
  const { t } = useTranslation();
  return (
    <footer className={styles.footer}>
      {problem && (
        <Banner
          tone={problem.tone}
          className={styles.problem}
          onDismiss={onDismissProblem}
          actions={
            problem.action && (
              <Button size="small" variant="primary" onPress={problem.action.onPress}>
                {problem.action.label}
              </Button>
            )
          }
        >
          <span className={styles.problemTitle}>{problem.title}</span>
          {problem.hint && <span className={styles.problemHint}>{problem.hint}</span>}
        </Banner>
      )}
      <div className={styles.bar}>
        <div className={styles.choice}>
          <span className={styles.chosen}>
            <span className={styles.chosenIcon} aria-hidden="true">
              {chosenCount > 1 ? <Folders /> : isLinux ? <Box /> : <Folder />}
            </span>
            <span className={styles.chosenName}>
              {chosenCount > 1
                ? t('desktopPicker.footer.chosenMany', { count: chosenCount })
                : chosenName}
            </span>
          </span>
          {note && (
            <p id={noteId} className={styles.note} data-tone={note.tone}>
              <span className={styles.noteIcon} aria-hidden="true">
                {NOTE_ICONS[note.tone]}
              </span>
              <span className={styles.noteText} data-with-path={note.path ? true : undefined}>
                {note.text}
              </span>
              {note.path && (
                <code className={`${styles.path} selectable`} translate="no" title={note.path}>
                  {note.path}
                </code>
              )}
            </p>
          )}
        </div>
        <div className={styles.buttons}>
          <Button onPress={onCancel} isDisabled={isCancelDisabled}>
            {t('desktopPicker.footer.cancel')}
          </Button>
          <Button
            variant="primary"
            onPress={onAccept}
            isDisabled={isAcceptDisabled}
            isPending={isAccepting}
            aria-describedby={note ? noteId : undefined}
            className={styles.accept}
          >
            {acceptText}
          </Button>
        </div>
      </div>
    </footer>
  );
}
