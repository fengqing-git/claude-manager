import type { TFunction } from 'i18next';
import { commandLine, splitArguments } from '@/features/mcp/mcpServer';
import type {
  AgentCli,
  HostAgent,
  HostAgentKind,
  NewHostAgent,
  UpdateHostAgent,
} from '@/ipc/types';
import { isCliModel, takesEffort } from '../../model/cliModel';
import type { AgentIdentity } from '../../people/agentKind';

export interface AgentDraft {
  kind: HostAgentKind;
  /** The catalog id of a `cli` agent; empty for every other kind. */
  cli: string;
  name: string;
  program: string;
  /** Typed on one line; only custom commands have any. */
  args: string;
  model: string;
  /** Empty for the agent's own default. */
  effort: string;
  /** A Codex agent's own `CODEX_HOME`; empty for the usual one. */
  codexHome: string;
}

export type AgentProblem =
  | 'nameRequired'
  | 'programAbsolute'
  | 'argsQuote'
  | 'homeAbsolute'
  | 'modelInvalid';

/**
 * Kinds whose models and efforts are read from the program itself. A catalog CLI says what it
 * takes for itself (`CliModelFields`); the rest decide alone.
 */
export function asksForModels(kind: HostAgentKind): boolean {
  return kind === 'codex' || kind === 'claude_code' || kind === 'antigravity';
}

const hasChoices = (kind: HostAgentKind) => kind === 'cli' || asksForModels(kind);

const ABSOLUTE = /^(?:\/|[A-Za-z]:\\)/;

export function isAbsoluteProgram(program: string): boolean {
  return ABSOLUTE.test(program.trim());
}

export const EMPTY_DRAFT: AgentDraft = {
  kind: 'codex',
  cli: '',
  name: '',
  program: '',
  args: '',
  model: '',
  effort: '',
  codexHome: '',
};

export function draftOf(agent: HostAgent): AgentDraft {
  return {
    kind: agent.kind,
    cli: agent.cli?.id ?? '',
    name: agent.name,
    program: agent.program,
    args: agent.args.length > 0 ? commandLine(agent.args[0] ?? '', agent.args.slice(1)) : '',
    model: agent.model ?? '',
    effort: agent.effort ?? '',
    codexHome: agent.codexHome ?? '',
  };
}

/**
 * A draft without what its catalog CLI does not take: a model or an effort when it takes none,
 * and an effort that only goes with a model when there is none.
 */
export function takenBy(cli: AgentCli | undefined, draft: AgentDraft): AgentDraft {
  if (!cli) return draft;
  const model = cli.takesModel ? draft.model.trim() : '';
  const keepsEffort = takesEffort(cli) && !(cli.effortNeedsModel && model === '');
  return { ...draft, model, effort: keepsEffort ? draft.effort : '' };
}

/** What keeps a draft from being saved, field by field; empty when it can be. */
export function agentProblems(draft: AgentDraft): Partial<Record<keyof AgentDraft, AgentProblem>> {
  return {
    ...(draft.name.trim() ? {} : { name: 'nameRequired' as const }),
    ...(ABSOLUTE.test(draft.program.trim()) ? {} : { program: 'programAbsolute' as const }),
    ...(draft.kind === 'custom' && splitArguments(draft.args) === null
      ? { args: 'argsQuote' as const }
      : {}),
    ...(draft.kind === 'codex' && draft.codexHome.trim() && !ABSOLUTE.test(draft.codexHome.trim())
      ? { codexHome: 'homeAbsolute' as const }
      : {}),
    ...(draft.kind === 'cli' && draft.model.trim() && !isCliModel(draft.model.trim())
      ? { model: 'modelInvalid' as const }
      : {}),
  };
}

/** `agent.concurrency` means nothing any more: each card has its seats. It goes back as it was. */
export function toNewAgent(draft: AgentDraft, agent?: HostAgent): NewHostAgent {
  return {
    name: draft.name.trim(),
    kind: draft.kind,
    cli: draft.kind === 'cli' && draft.cli ? draft.cli : null,
    program: draft.program.trim(),
    args: draft.kind === 'custom' ? (splitArguments(draft.args) ?? []) : [],
    // Ids as the agent's own list gave them, or as typed for a catalog CLI; the other kinds
    // leave both to the agent.
    model: hasChoices(draft.kind) ? draft.model.trim() || null : null,
    effort: hasChoices(draft.kind) ? draft.effort || null : null,
    concurrency: agent?.concurrency ?? 1,
    codexHome: draft.kind === 'codex' ? draft.codexHome.trim() || null : null,
  };
}

/**
 * The settings `team.updateAgent` takes: an agent's kind never changes, and the daemon refuses
 * any field it does not expect. It replaces every field, so the Codex home goes back with them.
 */
export function toAgentUpdate(agent: HostAgent, draft: AgentDraft): UpdateHostAgent {
  const { name, program, args, model, effort, concurrency, codexHome } = toNewAgent(draft, agent);
  return { agent: agent.id, name, program, args, model, effort, concurrency, codexHome };
}

/** 「Codex」 or 「OpenCode」, or 「Codex 2」 when that name is taken. */
export function defaultName(agent: AgentIdentity, taken: readonly string[], t: TFunction): string {
  const base =
    agent.kind === 'cli' && agent.cli ? agent.cli.name : t(`crewLineup.agentName.${agent.kind}`);
  if (!taken.includes(base)) return base;
  for (let number = 2; ; number += 1) {
    const name = `${base} ${number}`;
    if (!taken.includes(name)) return name;
  }
}
