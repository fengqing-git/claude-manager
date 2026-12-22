// A conversation's move to the account's Claude Desktop, from the person asking for it until
// Claude Desktop has it, or the person read why it did not go: kept per conversation, for the
// strip under the card, its tab and its row. `moveFlow.ts` takes each on its way.
import { create } from 'zustand';
import type { ApiError, DesktopAnswer, InstanceId } from '@/ipc/types';
import type { WorkKind } from './work';

export interface MoveSubject {
  instance: InstanceId;
  /** The account's slot, whose tabs may hold it. */
  slot: number;
  session: string;
  /** What the list calls it. */
  title: string;
}

/** Why a conversation did not go, or may not have. */
export type MoveProblem =
  | { kind: 'answer'; answer: Exclude<DesktopAnswer, 'opened'> }
  | { kind: 'refused'; error: ApiError }
  /** Claude Desktop itself did not open. */
  | { kind: 'opening'; error: ApiError };

export type MoveStep =
  /** Claude Desktop is on its way up. */
  | { kind: 'opening' }
  /** What it still does here ends only as the person says. */
  | { kind: 'asking' }
  /** Until what it does here is done. */
  | { kind: 'waiting'; work: WorkKind }
  /** It ends here, and Claude Desktop opens it. */
  | { kind: 'handing' }
  | { kind: 'failed'; problem: MoveProblem };

export interface Move extends MoveSubject {
  key: string;
  step: MoveStep;
}

interface Moves {
  /** By `moveKey`, in the order they were asked for. */
  moves: Readonly<Record<string, Move>>;
}

export const useMoves = create<Moves>()(() => ({ moves: {} }));

export function moveKey(instance: InstanceId, session: string): string {
  return `${instance} ${session}`;
}

export function moveOf(instance: InstanceId, session: string | null): Move | undefined {
  return session === null ? undefined : useMoves.getState().moves[moveKey(instance, session)];
}

export function showMove(subject: MoveSubject, step: MoveStep): void {
  const key = moveKey(subject.instance, subject.session);
  useMoves.setState(({ moves }) => ({ moves: { ...moves, [key]: { ...subject, key, step } } }));
}

export function dropMove(key: string): void {
  useMoves.setState(({ moves }) => {
    const { [key]: _gone, ...rest } = moves;
    return { moves: rest };
  });
}

/** Accounts whose strip is on screen, by how many show it. */
const strips = new Map<InstanceId, number>();

/** The account's strip is on screen until what this returns is called. */
export function stripShown(instance: InstanceId): () => void {
  strips.set(instance, (strips.get(instance) ?? 0) + 1);
  return () => {
    const left = (strips.get(instance) ?? 1) - 1;
    if (left > 0) strips.set(instance, left);
    else strips.delete(instance);
  };
}

export function isStripShown(instance: InstanceId): boolean {
  return strips.has(instance);
}
