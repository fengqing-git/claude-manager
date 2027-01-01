// What the accounts' Antigravity offers in the preview, its own pick first. Made up.
import type { ModelChoice, PermissionModeId } from '@/gen/proto';
import type { ProviderSignIn } from '../../types';

/** With an API key. */
export const MOCK_AGY_MODELS: readonly ModelChoice[] = [
  {
    id: 'gemini-mock-pro',
    label: 'Gemini Mock Pro',
    description: 'For demanding work.',
    efforts: ['low', 'medium', 'high'],
    defaultEffort: 'high',
  },
  {
    id: 'gemini-mock-flash',
    label: 'Gemini Mock Flash',
    description: 'Faster, for everyday changes.',
    efforts: ['low', 'medium', 'high'],
    defaultEffort: 'medium',
  },
  {
    id: 'claude-mock-sonnet',
    label: 'Claude Mock Sonnet',
    description: 'Of the other models.',
    efforts: ['low', 'medium', 'high'],
    defaultEffort: 'medium',
  },
];

const ACCOUNT_MODELS: readonly ModelChoice[] = MOCK_AGY_MODELS.slice(0, 2).map((model) => ({
  ...model,
  efforts: [...(model.efforts ?? []), 'xhigh'],
}));

export interface AgyOffer {
  models: readonly ModelChoice[];
  modes: readonly PermissionModeId[];
}

/** What a conversation may pick from: a Google account and a key are not offered the same. */
export function agyOffer(signIn: ProviderSignIn | undefined): AgyOffer {
  const isAccount = signIn?.kind === 'account';
  return {
    models: isAccount ? ACCOUNT_MODELS : MOCK_AGY_MODELS,
    modes: ['default', 'acceptEdits', 'plan', ...(isAccount ? (['auto'] as const) : []), 'bypass'],
  };
}
