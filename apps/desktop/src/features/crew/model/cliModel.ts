// The model and effort of an agent CLI from the catalog. A model is picked from what the CLI
// lists or typed; either way its id is the CLI's own word, shown and compared as it is.
import type { AgentCli, AgentModel, AgentOptionsQuery, HostAgent } from '@/ipc/types';

/** The same rule as the daemon's `limits::cli_model`: one plain argument, never an option. */
const CLI_MODEL = /^[A-Za-z0-9][A-Za-z0-9._:/@+~=,[\]-]{0,127}$/;

/** Rows drawn at most: some CLIs list every model of every provider they know. */
const MAX_SHOWN = 200;

export function isCliModel(id: string): boolean {
  return CLI_MODEL.test(id);
}

/** Whose models `team.agentOptions` is asked for; nobody's when there is no such agent. */
export function askedOf(agent: HostAgent | undefined): Omit<AgentOptionsQuery, 'refresh'> {
  if (!agent) return { kind: 'custom', program: '' };
  const { kind, cli, program, codexHome } = agent;
  return { kind, cli: cli?.id, program, codexHome };
}

/** Whether an agent can be asked for its models; those of the other catalog CLIs are typed. */
export function listsModels(agent: HostAgent | undefined): boolean {
  if (!agent) return false;
  return agent.kind !== 'cli' || agent.cli?.listsModels === true;
}

/** Whether a CLI takes a reasoning effort at all. */
export function takesEffort({ efforts = [] }: AgentCli): boolean {
  return efforts.length > 0;
}

/** The efforts to offer with `model`: what the list says of it, or else every one the CLI takes. */
export function cliEfforts(
  { efforts = [], effortNeedsModel }: AgentCli,
  models: readonly AgentModel[],
  model: string,
): readonly string[] {
  if (effortNeedsModel && model === '') return [];
  return models.find((each) => each.id === model)?.efforts ?? efforts;
}

/** Whether `offered` are just all the CLI takes, of which a model may lack some. */
export function areUsual({ efforts = [] }: AgentCli, offered: readonly string[]): boolean {
  return offered.length === efforts.length && efforts.every((effort) => offered.includes(effort));
}

export interface FoundModels {
  shown: readonly AgentModel[];
  /** How many more there are than can be shown. */
  more: number;
}

/** The models whose id or name holds every word typed, the one called exactly so first. */
export function findModels(models: readonly AgentModel[], typed: string): FoundModels {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  const found = models.filter(({ id, label }) => {
    const text = `${id} ${label}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
  const exact = found.filter(({ id }) => id === typed.trim());
  const ordered = exact.length > 0 ? [...exact, ...found.filter((e) => !exact.includes(e))] : found;
  return { shown: ordered.slice(0, MAX_SHOWN), more: Math.max(0, ordered.length - MAX_SHOWN) };
}
