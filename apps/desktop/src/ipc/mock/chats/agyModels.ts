// The controls of a conversation with Antigravity in the preview: its modes, and the models and
// efforts its account's Antigravity offers.
import { fittingEffort } from '@/features/claudeChat/modelCatalog';
import type { ChatControls, ModelChoice, StartChat } from '@/gen/proto';
import type { AgyOffer } from '../agy/models';
import type { ModelControls } from './codexModels';

/** What it runs on once `model` is picked of `models`, at `effort` or the nearest it takes. */
export function agyModelControls(
  models: readonly ModelChoice[],
  model?: string,
  effort?: string,
): ModelControls {
  const row = models.find(({ id }) => id === model) ?? models[0];
  const efforts = [...(row?.efforts ?? [])];
  const wanted = effort ?? row?.defaultEffort;
  const fitting = wanted && (fittingEffort(wanted, efforts) ?? wanted);
  return {
    models: [...models],
    ...(row ? { model: row.id } : {}),
    efforts,
    ...(fitting ? { effort: fitting } : {}),
  };
}

/**
 * The controls it starts with, as its start asked for them. What was picked under another sign-in
 * may be gone: then it starts as it would without having been asked.
 */
export function agyControls(
  { mode, model, effort }: Pick<StartChat, 'mode' | 'model' | 'effort'>,
  { models, modes }: AgyOffer,
): ChatControls {
  const isThere = models.some(({ id }) => id === model);
  return {
    mode: mode && modes.includes(mode) ? mode : 'default',
    modes: [...modes],
    ...agyModelControls(models, model, effort),
    ...(model && isThere ? { pickedModel: model } : {}),
  };
}
