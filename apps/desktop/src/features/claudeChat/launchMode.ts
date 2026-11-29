import type { ChatMode } from './chatModel';
import { isEffort } from './modelCatalog';

// Full access is the CLI's own bypass, which it allows only from launch; so is the mode a tab
// starts in after leaving it. `default` is the CLI's long-standing name for manual approval.

const LAUNCH_ARGS: Record<ChatMode, readonly string[]> = {
  default: ['--permission-mode', 'default'],
  acceptEdits: ['--permission-mode', 'acceptEdits'],
  plan: ['--permission-mode', 'plan'],
  auto: ['--permission-mode', 'auto'],
  bypass: ['--dangerously-skip-permissions'],
};

/** The arguments that start `claude` in a mode; none leaves the CLI's own choice. */
export function launchArgs(mode: ChatMode | undefined): string[] {
  return mode ? [...LAUNCH_ARGS[mode]] : [];
}

/**
 * Settings for this launch only. The view asked before full access, so the CLI's own startup
 * warning is not asked again, and the account's settings keep no record of it.
 */
export function launchSettings(mode: ChatMode | undefined): Record<string, unknown> {
  return mode === 'bypass' ? { skipDangerousModePermissionPrompt: true } : {};
}

/** What `--model` and `/model` take: an alias or a full id, never anything read as more. */
const MODEL_NAME = /^[A-Za-z0-9][A-Za-z0-9._[\]-]{0,99}$/;

export function isModelName(value: string): boolean {
  return MODEL_NAME.test(value);
}

/** Starts `claude` on a model for that session alone: the account's default stays as it is. */
export function modelArgs(model: string | null): string[] {
  return model !== null && isModelName(model) ? ['--model', model] : [];
}

/** Starts `claude` at an effort for that session alone: the model's saved default stays as it is. */
export function effortArgs(level: string | null): string[] {
  return isEffort(level) ? ['--effort', level] : [];
}
