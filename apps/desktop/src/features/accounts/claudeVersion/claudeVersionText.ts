import type { TFunction } from 'i18next';
import { useInstances } from '@/ipc/queries';
import type { ApiError } from '@/ipc/types';
import {
  type ClaudeVersionProblem,
  MINIMUM_CLAUDE_VERSION,
  newestPinnableVersion,
} from '@/lib/claudeVersion';

/** The sentence a version field shows under itself. */
export function claudeVersionProblemText(t: TFunction, problem: ClaudeVersionProblem): string {
  switch (problem.kind) {
    case 'empty':
      return t('accountForm.claudeVersion.errors.empty');
    case 'format':
      return t('accountForm.claudeVersion.errors.format', { example: MINIMUM_CLAUDE_VERSION });
    case 'too_old':
      return t('accountForm.claudeVersion.errors.too_old', { minimum: problem.minimum });
  }
}

/** The daemon's refusal of a version, as the field's own problem; null for other errors. */
export function claudeVersionServerProblem(error: ApiError | null): ClaudeVersionProblem | null {
  const params = error?.params ?? {};
  switch (error?.code) {
    case 'invalid_claude_version':
      return { kind: 'format' };
    case 'claude_version_too_old':
      return {
        kind: 'too_old',
        version: params.version ?? '',
        minimum: params.minimum ?? MINIMUM_CLAUDE_VERSION,
      };
    default:
      return null;
  }
}

/** An example worth typing: the newest version any account runs, else the oldest accepted. */
export function useClaudeVersionPlaceholder(): string {
  const { data: instances } = useInstances();
  const running = instances?.map((view) => view.status.claudeCode?.version) ?? [];
  return newestPinnableVersion(running) ?? MINIMUM_CLAUDE_VERSION;
}
