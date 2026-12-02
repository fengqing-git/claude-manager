import { useEffect, useRef, useState } from 'react';
import { FieldError, Input, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember } from '@/ipc/types';
import { MAX_NAME_CHARS } from '../model/limits';
import { nameProblem } from '../model/names';
import styles from './MainPanel.module.css';
import { useTyping } from './useTyping';

/**
 * The card's name, kept as it is typed once it can be; a name the project has already is said
 * kindly and waits for another, and leaving puts back the one the card has.
 */
export function NameField({
  member,
  members,
  autoFocus,
  onName,
}: {
  member: CrewMember;
  members: readonly CrewMember[];
  autoFocus?: boolean;
  onName: (name: string) => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const value = draft ?? member.name;
  const problem = draft === null ? null : nameProblem(draft, members, member.id);
  /** The name it had when the typing began. */
  const before = useRef(member.name);
  const { typed, composition } = useTyping((next) => {
    const isFine = nameProblem(next, members, member.id) === null;
    onName(isFine ? next.trim() : before.current);
  });
  useEffect(() => {
    if (!autoFocus) return;
    const timer = window.setTimeout(() => input.current?.select(), 0);
    return () => window.clearTimeout(timer);
  }, [autoFocus]);
  return (
    <TextField
      aria-label={t('crewLineup.editor.name')}
      value={value}
      isInvalid={problem !== null}
      className={styles.nameField}
      onChange={(next) => {
        setDraft(next);
        typed(next);
      }}
      onFocus={() => {
        before.current = member.name;
      }}
      onBlur={() => setDraft(null)}
      onKeyDown={(event) => {
        if (event.key === 'Enter') input.current?.blur();
        else event.continuePropagation();
      }}
    >
      <Input ref={input} className={styles.nameInput} spellCheck={false} {...composition} />
      <FieldError className={styles.nameProblem}>
        {problem && t(`crewLineup.name.${problem}`, { name: value.trim(), max: MAX_NAME_CHARS })}
      </FieldError>
    </TextField>
  );
}
