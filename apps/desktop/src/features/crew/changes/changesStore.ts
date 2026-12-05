// What the 改動 view keeps for each task while the app runs: whether it is open, which file,
// and the comments not sent yet.
import { create } from 'zustand';
import { type LineComment, type LineRef, lineKey } from './changesModel';

export interface TaskChanges {
  isOpen: boolean;
  /** The file looked at; null: the first one. */
  path: string | null;
  /** A line to bring into view once its file is drawn. */
  reveal: { path: string; line: number } | null;
  comments: Readonly<Record<string, LineComment>>;
  note: string;
}

const EMPTY: TaskChanges = { isOpen: false, path: null, reveal: null, comments: {}, note: '' };

const useStore = create<{ tasks: Readonly<Record<string, TaskChanges>> }>()(() => ({ tasks: {} }));

function change(task: string, patch: (now: TaskChanges) => Partial<TaskChanges>): void {
  useStore.setState(({ tasks }) => {
    const now = tasks[task] ?? EMPTY;
    return { tasks: { ...tasks, [task]: { ...now, ...patch(now) } } };
  });
}

export function useTaskChanges(task: string): TaskChanges {
  return useStore((state) => state.tasks[task] ?? EMPTY);
}

export function openChanges(task: string, at?: { path: string; line?: number }): void {
  change(task, () => ({
    isOpen: true,
    ...(at && {
      path: at.path,
      reveal: at.line === undefined ? null : { path: at.path, line: at.line },
    }),
  }));
}

export function closeChanges(task: string): void {
  change(task, () => ({ isOpen: false, reveal: null }));
}

export function selectFile(task: string, path: string): void {
  change(task, () => ({ path, reveal: null }));
}

export function doneRevealing(task: string): void {
  change(task, () => ({ reveal: null }));
}

export function saveComment(task: string, comment: LineComment): void {
  change(task, (now) => ({ comments: { ...now.comments, [lineKey(comment)]: comment } }));
}

export function removeComment(task: string, ref: LineRef): void {
  change(task, (now) => {
    const { [lineKey(ref)]: _removed, ...comments } = now.comments;
    return { comments };
  });
}

export function setSendNote(task: string, note: string): void {
  change(task, () => ({ note }));
}

export function clearSent(task: string): void {
  change(task, () => ({ comments: {}, note: '' }));
}

/** For tests: forgets every task's view. */
export function resetChanges(): void {
  useStore.setState({ tasks: {} });
}
