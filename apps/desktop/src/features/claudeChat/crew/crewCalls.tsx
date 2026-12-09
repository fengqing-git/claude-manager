// What 駕駛員's crew cards in a conversation draw from and lead to: the project's tasks as they are
// now, what each was called, and opening one beside the conversation (or in the middle). Outside
// the 協作 page the cards have none of it, and read as plain records.
import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useCrewClosedTitles, useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewMember, CrewProject, CrewTask } from '@/ipc/types';
import type { ToolChild } from '../chatModel';
import { titleInAnswer } from './crewTools';

export interface CrewCalls {
  project: CrewProject;
  taskOf: (id: string) => CrewTask | undefined;
  /** What a task is called, closed ones too as far as they were read. */
  titleOf: (id: string) => string | undefined;
  /** A task is named that nothing read calls anything: the closed ones are read. */
  wantTitles: () => void;
  memberNamed: (name: string) => CrewMember | undefined;
  open: (task: string, at: 'side' | 'middle') => void;
}

const Calls = createContext<CrewCalls | null>(null);

export function CrewCallsProvider({
  project,
  onOpen,
  children,
}: {
  project: CrewProject;
  onOpen: (task: string, at: 'side' | 'middle') => void;
  children: ReactNode;
}) {
  const { data: tasks } = useCrewOpenTasks(project.id);
  const [wantedIn, setWantedIn] = useState<string | null>(null);
  const { data: closed } = useCrewClosedTitles(project.id, wantedIn === project.id);
  // A task that was open here once keeps its name as it closes.
  const seen = useRef(new Map<string, string>()).current;
  for (const task of tasks ?? []) seen.set(task.id, task.title);
  const isRead = tasks !== undefined;
  const wantTitles = useCallback(() => {
    if (isRead) setWantedIn(project.id);
  }, [isRead, project.id]);
  const calls = useMemo<CrewCalls>(() => {
    const byId = new Map((tasks ?? []).map((task) => [task.id, task]));
    const byName = new Map(project.members.map((member) => [member.name.toLowerCase(), member]));
    return {
      project,
      taskOf: (id) => byId.get(id),
      titleOf: (id) => byId.get(id)?.title ?? seen.get(id) ?? closed?.get(id),
      wantTitles,
      memberNamed: (name) =>
        byName.get(name.toLowerCase()) ?? project.members.find((member) => member.id === name),
      open: onOpen,
    };
  }, [project, tasks, closed, seen, wantTitles, onOpen]);
  return <Calls.Provider value={calls}>{children}</Calls.Provider>;
}

export function useCrewCalls(): CrewCalls | null {
  return useContext(Calls);
}

/**
 * What tasks are called in a call's row: as they are now, else as the call's own answer said, else
 * as the closed ones' list does, which is read once a row names a task nothing else does.
 */
export function useTaskTitles(tools: readonly ToolChild[]): (id: string) => string | undefined {
  const calls = useCrewCalls();
  const unknown = useRef(false);
  unknown.current = false;
  useEffect(() => {
    if (unknown.current) calls?.wantTitles();
  });
  return (id) => {
    const known = calls?.titleOf(id) ?? firstTitle(tools, id);
    if (known === undefined) unknown.current = true;
    return known;
  };
}

function firstTitle(tools: readonly ToolChild[], id: string): string | undefined {
  for (const tool of tools) {
    const title = titleInAnswer(tool, id);
    if (title) return title;
  }
  return undefined;
}
