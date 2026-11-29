import type { HostAgentKind, TeamJob } from '@/ipc/types';

const SESSION = /^[A-Za-z0-9._:-]{1,128}$/;

const PROGRAMS: Partial<Record<HostAgentKind, (session: string) => string>> = {
  codex: (session) => `codex resume ${session}`,
  claude_code: (session) => `claude --resume ${session}`,
  antigravity: (session) => `agy --conversation ${session}`,
};

/**
 * What to paste in a terminal to carry an agent's task on by hand, in its worktree: the
 * folder quoted for the shell, the session id only when it looks like one. Null for agents
 * that can't be resumed this way.
 */
export function resumeCommand(
  job: Pick<TeamJob, 'session' | 'worktree'>,
  kind: HostAgentKind | null,
  isWindows: boolean,
): string | null {
  const program = kind ? PROGRAMS[kind] : undefined;
  if (!program || !job.session || !SESSION.test(job.session)) return null;
  const resume = program(job.session);
  if (isWindows) {
    return `Set-Location -LiteralPath '${job.worktree.replaceAll("'", "''")}'; ${resume}`;
  }
  return `cd '${job.worktree.replaceAll("'", `'\\''`)}' && ${resume}`;
}
