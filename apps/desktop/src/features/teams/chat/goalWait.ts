// Why a goal waits for 監工, from what the daemon says of it (docs/role-teams.md, 監工的對話).
import type { Team, TeamGoal, TeamMemberName, TeamWorkerView } from '@/ipc/types';
import { viewOf, workerKey } from '../model/workers';

export type GoalWait =
  /** The server paused the chat engine: no lead takes a new turn until it is back. */
  | { kind: 'engine' }
  /** The lead could not be given the goal's folder; `folder` when it can be told which. */
  | { kind: 'folder'; lead: TeamMemberName | null; folder: string | null }
  /** The lead's Claude Code did not get ready in time: trying again starts it afresh. */
  | { kind: 'notReady'; lead: TeamMemberName | null }
  /** The member that comes back first is paused, and only the person can resume it. */
  | { kind: 'held'; lead: TeamMemberName }
  /** The member that comes back first, and when its usage does. */
  | { kind: 'until'; lead: TeamMemberName; until: string }
  /** The member that comes back first, with no time for it (signed out, not running). */
  | { kind: 'member'; lead: TeamMemberName }
  /** No account in the lead role can take it. */
  | { kind: 'nobody' };

/**
 * The goal's folder as the person knows it: one of the team's folders that the daemon's reason
 * names, else the team's only folder. The goal itself does not carry its folder.
 */
export function goalFolder(team: Team, reason: string): string | null {
  const named = team.folders.filter((folder) => reason.includes(folder));
  const longest = named.sort((first, second) => second.length - first.length)[0];
  if (longest) return longest;
  return team.folders.length === 1 ? (team.folders[0] ?? null) : null;
}

export function goalWaitOf(
  goal: TeamGoal,
  team: Team,
  workers: readonly TeamWorkerView[] | undefined,
): GoalWait | null {
  if (goal.state !== 'waiting_lead') return null;
  const waiting = goal.waiting;
  if (waiting?.cause === 'engine_paused') return { kind: 'engine' };
  const lead = waiting?.worker ?? null;
  if (waiting?.cause === 'folder_not_shared') {
    // A daemon from before `TeamGoal.folder` leaves it out: then the team's folders tell.
    return { kind: 'folder', lead, folder: goal.folder ?? goalFolder(team, waiting.reason) };
  }
  if (waiting?.cause === 'claude_not_ready') return { kind: 'notReady', lead };
  if (!lead) return { kind: 'nobody' };
  if (viewOf(workers, workerKey(lead.worker))?.state === 'held') return { kind: 'held', lead };
  if (waiting?.until) return { kind: 'until', lead, until: waiting.until };
  return { kind: 'member', lead };
}

/** The last part of a folder's path, as a name. */
export function folderName(folder: string): string {
  return folder.split(/[\\/]/).filter(Boolean).pop() ?? folder;
}
