// What a card's editor may offer for its model, effort and speed. An account takes what its Claude
// Code offers, or any other model by its id; an agent takes what it said it offers, and one that
// offers nothing, cannot be asked, or is gone gets none.
import {
  type ModelChoice as ModelRow,
  modelLabel,
  NO_ROWS,
  offeredEfforts,
  rowOf,
} from '@/features/claudeChat/modelCatalog';
import type { AgentOptions, AgentTier, CrewMember, HostAgent, TeamMemberRef } from '@/ipc/types';
import type { MemberPatch } from '../edits/memberPatch';
import { STANDARD_TIER } from './tiers';

export interface ModelChoice extends ModelRow {
  /** The efforts it takes, lowest first; empty when it takes none. */
  efforts: readonly string[];
  /** The speeds it lists besides the standard one; only Codex's models list any. */
  tiers: readonly AgentTier[];
}

export interface Choices {
  /** An account's earlier models come last. */
  models: readonly ModelChoice[];
  /** The model in use when none is set, when known. */
  fallback: ModelChoice | null;
  /** The efforts to choose from while which model is in use, or what it takes, is not known. */
  usualEfforts: readonly string[];
  /** Whether a model the list does not have may be given by its id. */
  takesAnyModel: boolean;
  state: 'ready' | 'loading' | 'unreadable';
}

/** What an account's Claude Code offers (`useAccountModels`), as far as it is known. */
export interface AccountModels {
  rows: readonly ModelRow[];
  /** The full name of the model it picks when a card names none. */
  defaultModel?: string | undefined;
  isPending: boolean;
}

const NONE: Choices = {
  models: [],
  fallback: null,
  usualEfforts: [],
  takesAnyModel: false,
  state: 'ready',
};
const UNKNOWN: AccountModels = { rows: NO_ROWS, isPending: false };

function accountChoices({ rows, defaultModel, isPending }: AccountModels): Choices {
  const usualEfforts = offeredEfforts(rows);
  const models = rows.map((row) => ({ ...row, efforts: row.efforts ?? usualEfforts, tiers: [] }));
  return {
    models,
    fallback: rowOf(defaultModel, models) ?? null,
    usualEfforts,
    takesAnyModel: true,
    state: isPending ? 'loading' : 'ready',
  };
}

export function choicesOf(
  worker: TeamMemberRef,
  agent: HostAgent | undefined,
  options: { data?: AgentOptions; isPending: boolean },
  account: AccountModels = UNKNOWN,
): Choices {
  if ('account' in worker) return accountChoices(account);
  if (!agent) return NONE;
  const { data } = options;
  if (!data) return { ...NONE, state: options.isPending ? 'loading' : 'unreadable' };
  if (data.problem) return { ...NONE, state: 'unreadable' };
  const models = data.models.map((model) => ({
    value: model.id,
    name: model.label,
    efforts: model.efforts,
    tiers: agent.kind === 'codex' ? (model.tiers ?? []) : [],
  }));
  const isDefault = data.models.findIndex((model) => model.isDefault);
  const fallback = models.find((model) => model.value === agent.model) ?? models[isDefault] ?? null;
  return {
    ...NONE,
    models,
    fallback,
    usualEfforts: (fallback ?? models[0])?.efforts ?? [],
  };
}

/** The model in use once `model` (or the default) is chosen, when it is known. */
function inUse(choices: Choices, model: string | undefined): ModelChoice | undefined {
  return (model === undefined ? choices.fallback : rowOf(model, choices.models)) ?? undefined;
}

/** The efforts on offer once `model` (or the default) is the model in use. */
export function effortsFor(choices: Choices, model: string | undefined): readonly string[] {
  return inUse(choices, model)?.efforts ?? choices.usualEfforts;
}

/** The speeds the model in use lists; none when which model that is is not known. */
export function tiersFor(choices: Choices, model: string | undefined): readonly AgentTier[] {
  return inUse(choices, model)?.tiers ?? [];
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

/** What choosing `model` changes: an effort or a speed it does not take goes with the old one. */
export function patchForModel(
  choices: Choices,
  { effort, tier }: Pick<CrewMember, 'effort' | 'tier'>,
  model: string | undefined,
): MemberPatch {
  const keepsEffort = effort === undefined || effortsFor(choices, model).includes(effort);
  return {
    model,
    ...(keepsEffort ? {} : { effort: undefined }),
    ...(keepsTier(choices, model, tier) ? {} : { tier: undefined }),
  };
}

export function modelName(choices: Choices, model: string): string {
  return modelLabel(model, choices.models);
}
