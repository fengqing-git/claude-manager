import { GitBranch } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { WorktreeItem } from '../chatModel';
import { ICON_SM } from '../kit/icons';
import styles from './WorktreeRow.module.css';

/** What the row says of a `worktree` item: its place in the conversation is not its concern. */
export type WorktreeRowItem = Pick<
  WorktreeItem,
  'change' | 'name' | 'branch' | 'base' | 'defaultBranch'
>;

/** Stands where a name goes while its sentence is translated. No translation contains it. */
const SLOT = '\uE000';

/** A translated phrase with the name it carries set apart, wherever the language puts it. */
function named(phrase: string, name: string): ReactNode {
  const at = phrase.indexOf(SLOT);
  if (at < 0) return phrase;
  return (
    <>
      {phrase.slice(0, at)}
      <span className={styles.name}>{name}</span>
      {phrase.slice(at + SLOT.length)}
    </>
  );
}

/** One quiet line where the session's worktree changed: made, opened, entered or left. */
export function WorktreeRow({ item }: { item: WorktreeRowItem }) {
  const { t } = useTranslation();
  const { change, name, branch, base, defaultBranch } = item;

  const what = (): ReactNode => {
    switch (change) {
      case 'created':
        return named(t('chat.worktree.row.created', { name: SLOT }), name);
      case 'opened':
        return named(t('chat.worktree.row.opened', { name: SLOT }), name);
      case 'entered':
        return name
          ? named(t('chat.worktree.row.entered', { name: SLOT }), name)
          : t('chat.worktree.row.enteredUnnamed');
      case 'left':
        return name
          ? named(t('chat.worktree.row.left', { name: SLOT }), name)
          : t('chat.worktree.row.leftUnnamed');
    }
  };

  const parts: { key: string; text: ReactNode }[] = [{ key: 'what', text: what() }];
  if (branch && change !== 'left') {
    parts.push({
      key: 'branch',
      text: named(t('chat.worktree.row.branch', { branch: SLOT }), branch),
    });
  }
  // Only a worktree made here started from somewhere this session chose.
  if (change === 'created' && base !== null) {
    parts.push({
      key: 'base',
      text:
        base === 'head'
          ? t('chat.worktree.row.fromHead')
          : defaultBranch
            ? named(t('chat.worktree.row.fromBranch', { branch: SLOT }), defaultBranch)
            : t('chat.worktree.row.fromDefault'),
    });
  }

  return (
    <div className={styles.row}>
      <GitBranch {...ICON_SM} />
      <p className={styles.text}>
        {parts.map((part, index) => (
          <span key={part.key} className={styles.part}>
            {part.text}
            {index < parts.length - 1 && <span className={styles.dot}> · </span>}
          </span>
        ))}
      </p>
    </div>
  );
}
