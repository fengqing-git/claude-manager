// What a card's editor may offer for its model, effort and speed. An account takes Claude Code's
// models and efforts; an agent takes what it said it offers, and one that offers nothing, cannot
// be asked, or is gone gets none.
import { EFFORTS, MORE_MODELS, mainModels, modelLabel } from '@/features/claudeChat/modelCatalog';
import type { AgentOptions, AgentTier, HostAgent, TeamMemberRef } from '@/ipc/types';
import { STANDARD_TIER } from './tiers';

/** The models an account's card may name, as the chat's picker lists them before `/model` is read. */
export const CLAUDE_MODELS = [...mainModels([], []), ...MORE_MODELS];

export interface ModelChoice {
  value: string;
  label: string;
  /** The efforts it takes, lowest first; empty when it takes none. */
  efforts: readonly string[];
  /** The speeds it lists besides the standard one; only Codex's models list any. */
  tiers: readonly AgentTier[];
}

export interface Choices {
  models: readonly ModelChoice[];
  /** The model in use when none is set, when known. */
  fallback: ModelChoice | null;
  state: 'ready' | 'loading' | 'unreadable';
}

const NONE: Choices = { models: [], fallback: null, state: 'ready' };

export function choicesOf(
  worker: TeamMemberRef,
  agent: HostAgent | undefined,
  options: { data?: AgentOptions; isPending: boolean },
): Choices {
  if ('account' in worker) {
    return {
      ...NONE,
      models: CLAUDE_MODELS.map(({ value, name }) => ({
        value,
        label: name,
        efforts: EFFORTS,
        tiers: [],
      })),
    };
  }
  if (!agent) return NONE;
  const { data } = options;
  if (!data) return { ...NONE, state: options.isPending ? 'loading' : 'unreadable' };
  if (data.problem) return { ...NONE, state: 'unreadable' };
  const models = data.models.map((model) => ({
    value: model.id,
    label: model.label,
    efforts: model.efforts,
    tiers: agent.kind === 'codex' ? (model.tiers ?? []) : [],
  }));
  const isDefault = data.models.findIndex((model) => model.isDefault);
  return {
    models,
    fallback: models.find((model) => model.value === agent.model) ?? models[isDefault] ?? null,
    state: 'ready',
  };
}

/** The efforts on offer once `model` (or the default) is the model in use. */
export function effortsFor(choices: Choices, model: string | undefined): readonly string[] {
  const found = choices.models.find((each) => each.value === model);
  return (found ?? choices.fallback ?? choices.models[0])?.efforts ?? [];
}

/** The speeds the model in use lists; none when which model that is is not known. */
export function tiersFor(choices: Choices, model: string | undefined): readonly AgentTier[] {
  const found =
    model === undefined ? choices.fallback : choices.models.find((each) => each.value === model);
  return found?.tiers ?? [];
}

/** Whether a speed chosen still stands once `model` is the model in use. */
export function keepsTier(
  choices: Choices,
  model: string | undefined,
  tier: string | undefined,
): boolean {
  if (tier === undefined) return true;
  const tiers = tiersFor(choices, model);
  return tiers.length > 0 && (tier === STANDARD_TIER || tiers.some((each) => each.id === tier));
}

export function modelName(choices: Choices, model: string): string {
  return (
    choices.models.find((each) => each.value === model)?.label ?? modelLabel(model, CLAUDE_MODELS)
  );
}
