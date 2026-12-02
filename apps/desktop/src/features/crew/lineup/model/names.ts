// Names of member cards: unique in the project regardless of case.
import type { CrewMember } from '@/ipc/types';
import { charLength, MAX_NAME_CHARS } from './limits';

const fold = (name: string) => name.trim().toLowerCase();

export type NameProblem = 'empty' | 'long' | 'taken';

/** Why `name` cannot be the card `self`'s; null when it can. */
export function nameProblem(
  name: string,
  members: readonly Pick<CrewMember, 'id' | 'name'>[],
  self?: string,
): NameProblem | null {
  const wanted = fold(name);
  if (wanted === '') return 'empty';
  if (charLength(name.trim()) > MAX_NAME_CHARS) return 'long';
  return members.some((member) => member.id !== self && fold(member.name) === wanted)
    ? 'taken'
    : null;
}

/** `base`, or `base 2` when the project has one of that name. */
export function freeName(base: string, taken: readonly string[]): string {
  const used = new Set(taken.map(fold));
  if (!used.has(fold(base))) return base;
  for (let number = 2; ; number += 1) {
    const name = `${base} ${number}`;
    if (!used.has(fold(name))) return name;
  }
}
