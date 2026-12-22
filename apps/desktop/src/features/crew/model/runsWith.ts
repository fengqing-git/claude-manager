// What a task works with, by names people know: the model and effort its program said, else those
// chosen for it; an agent's own settings or its model list fill in what neither says. What only
// the worker itself knows (an account's Claude Code before it said) reads as its default.
import type { TFunction } from 'i18next';
import { type ModelChoice, modelLabel, NO_ROWS, rowOf } from '@/features/claudeChat/modelCatalog';
import type { AgentOptions, CrewTask, HostAgent } from '@/ipc/types';
import { STANDARD_TIER, tierLabel } from '../lineup/model/tiers';
import { effortLabel } from './effortLabel';

/** Words that leave the choice to the program rather than name a model or an effort. */
const UNNAMED = new Set(['default', 'auto']);

const named = (value: string | null | undefined): string | null => {
  const trimmed = value?.trim();
  return trimmed && !UNNAMED.has(trimmed) ? trimmed : null;
};

export interface RunsWith {
  /** The model's name; null when only its worker knows. */
  model: string | null;
  /** The effort's name; null when only its worker knows. */
  effort: string | null;
  /** False when the model in use is known to take no effort. */
  takesEffort: boolean;
  /** A speed above the standard one, by its name. */
  speed: string | null;
}

export function runsWith(
  task: Pick<CrewTask, 'worker' | 'model' | 'effort' | 'tier'>,
  agent: HostAgent | undefined,
  options: AgentOptions | undefined,
  /** What an account's Claude Code offers, as far as it is known. */
  offered: readonly ModelChoice[] = NO_ROWS,
): RunsWith {
  const isAgent = 'agent' in task.worker;
  const listed = isAgent && !options?.problem ? (options?.models ?? []) : [];
  const fallback = listed.find((model) => model.isDefault);
  const ownModel = isAgent ? agent?.model : undefined;
  const asked = task.model?.trim() || ownModel;
  const modelId = named(asked);
  const row = listed.find((model) => model.id === (modelId ?? fallback?.id));
  const shownModel = modelId ?? named(row?.id);
  // As its runs are given it: an agent CLI's own effort goes only with its own model.
  const ownEffort = agent?.cli && asked !== ownModel ? undefined : agent?.effort;
  const effort =
    named(task.effort) ?? (isAgent ? (named(ownEffort) ?? named(row?.defaultEffort)) : null);
  const efforts = (row ?? rowOf(modelId, offered))?.efforts;
  const tier = isAgent && task.tier !== STANDARD_TIER ? task.tier : undefined;
  return {
    model: row?.label ?? (modelLabel(shownModel, offered) || null),
    effort,
    takesEffort: effort !== null || efforts?.length !== 0,
    speed: tier ? tierLabel(tier, options) : null,
  };
}

export interface RunsWithWords {
  model: string;
  /** Null when the model takes no effort. */
  effort: string | null;
  /** Both in one sentence, for a label or a tip. */
  sentence: string;
}

/** Codex's effort that turns reasoning off. */
const NO_REASONING = 'none';

export function runsWithWords(runs: RunsWith, t: TFunction): RunsWithWords {
  const isOff = runs.effort === NO_REASONING;
  const effort =
    runs.effort === null ? null : isOff ? t('crew.runs.noReasoning') : effortLabel(runs.effort, t);
  const sentenceModel = runs.model ?? t('crew.runs.default');
  return {
    model: runs.model ?? t('crew.runs.defaultModel'),
    effort: !runs.takesEffort
      ? null
      : effort === null
        ? t('crew.runs.defaultEffort')
        : isOff
          ? effort
          : t('crew.runs.effort', { effort }),
    sentence: runs.takesEffort
      ? t('crew.runs.label', { model: sentenceModel, effort: effort ?? t('crew.runs.default') })
      : t('crew.runs.labelNoEffort', { model: sentenceModel }),
  };
}
