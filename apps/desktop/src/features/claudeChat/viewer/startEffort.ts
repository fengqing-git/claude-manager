// The effort a tab's `claude` starts at, as the model it starts on takes it.
import type { DaemonClient } from '@/ipc/client';
import type { ClaudeEngine } from '@/ipc/types';
import { fittingEffort, modelRows, rowOf } from '../modelCatalog';

interface Launch {
  instance: string;
  engine?: ClaudeEngine;
  /** The model the start names; null leaves it to Claude Code. */
  model: string | null;
  isResumed: boolean;
}

/**
 * `wanted`, or the nearest below it that the model has; null when the model takes none. The model
 * is the one named, else the account's own default. One taken up goes on with a model only its
 * Claude Code knows: there, and where the daemon cannot say, `wanted` stands.
 */
export async function startEffort(
  client: Pick<DaemonClient, 'call'>,
  { instance, engine, model, isResumed }: Launch,
  wanted: string,
): Promise<string | null> {
  if (isResumed && model === null) return wanted;
  try {
    const offered = await client.call('claude.models', {
      instance,
      ...(engine ? { engine } : {}),
    });
    const rows = modelRows(offered.models);
    return fittingEffort(wanted, rowOf(model ?? offered.defaultModel, rows)?.efforts, rows);
  } catch {
    return wanted;
  }
}
