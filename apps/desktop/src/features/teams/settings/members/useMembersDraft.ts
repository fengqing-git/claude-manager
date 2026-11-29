import { useCallback, useEffect, useRef, useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { TeamMember } from '@/ipc/types';
import { useTeamChange } from '../teamMutations';
import { settingsOf } from './memberModel';

/** Steps on a stepper that come together are kept as one change. */
const SAVE_DELAY_MS = 350;

interface Change {
  team: string;
  role: string;
  members: readonly TeamMember[];
  /** Counts every change made, so only the reply to the latest one hands the list back. */
  seq: number;
}

/**
 * A role's members as the person is changing them: the list shows each change at once, and
 * `teams.setMembers` keeps the whole list a moment later, the latest change winning. Saves go
 * one at a time, each sending the list as it is when its turn comes, and the draft gives way to
 * what the team has only on the reply to the latest change with nothing left to send — an
 * earlier reply never takes back an edit made since. A refused latest change puts back what the
 * team has.
 */
export function useMembersDraft(team: string, role: string, saved: readonly TeamMember[]) {
  const showError = useErrorToast();
  const [draft, setDraft] = useState<{ key: string; members: readonly TeamMember[] } | null>(null);
  const waiting = useRef<Change | null>(null);
  const seq = useRef(0);
  const chain = useRef<Promise<void>>(Promise.resolve());
  const timer = useRef<number | undefined>(undefined);
  const save = useTeamChange('teams.setMembers');
  // What changes with every render stays out of `flush`, which must keep its identity: a new
  // one would run the leave effect below and save a change before its time.
  const latest = useRef({ mutateAsync: save.mutateAsync, showError });
  latest.current = { mutateAsync: save.mutateAsync, showError };
  const key = `${team}/${role}`;

  const flush = useCallback(() => {
    window.clearTimeout(timer.current);
    chain.current = chain.current.then(async () => {
      const next = waiting.current;
      waiting.current = null;
      if (!next) return;
      try {
        await latest.current.mutateAsync({
          team: next.team,
          role: next.role,
          members: settingsOf(next.members),
        });
      } catch (error) {
        latest.current.showError(error);
      }
      if (next.seq === seq.current && waiting.current === null) setDraft(null);
    });
    return chain.current;
  }, []);

  const queue = useCallback(
    (next: readonly TeamMember[]) => {
      seq.current += 1;
      setDraft({ key, members: next });
      waiting.current = { team, role, members: next, seq: seq.current };
    },
    [key, team, role],
  );

  /** A change that may be followed by more, as stepping is: kept a moment later. */
  const change = useCallback(
    (next: readonly TeamMember[]) => {
      queue(next);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => void flush(), SAVE_DELAY_MS);
    },
    [flush, queue],
  );

  /** Keeps a change at once, as a drop or a removal is. */
  const changeNow = useCallback(
    (next: readonly TeamMember[]) => {
      queue(next);
      void flush();
    },
    [flush, queue],
  );

  // Another role, or leaving the page, keeps what was changed rather than dropping it.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new role saves the one left.
  useEffect(() => () => void flush(), [flush, key]);

  const members = draft && draft.key === key ? draft.members : saved;
  return { members, change, changeNow, isSaving: save.isPending };
}
