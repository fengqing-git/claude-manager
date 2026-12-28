import { useMemo } from 'react';
import { AS_WRITTEN } from '@/ui/asWritten';
import { CommandPieces } from '@/ui/CommandPieces';
import { commandParts } from '@/ui/commandText';
import styles from './GivenText.module.css';

/**
 * What a call was given, or a rule made of it, with any words of the card around it: every
 * character drawn where it is written, and one a reader would not see named.
 */
export function GivenText({ text }: { text: string }) {
  const parts = useMemo(() => commandParts(text), [text]);
  return (
    <span className={AS_WRITTEN}>
      <CommandPieces parts={parts} hidden={styles.hidden} />
    </span>
  );
}

/** The same as one string, for a name that is only read out. */
export function givenName(text: string): string {
  return commandParts(text)
    .map((part) => part.text)
    .join('');
}
