// What a copy of an account leaves out of its agents beside Claude: none of them stays signed in.
import type { TFunction } from 'i18next';
import { joinNames } from '@/features/accounts/settings/useNames';
import { type ProvidersOfAccount, providerName, providersOf } from '@/features/claudeChat/provider';
import { currentLanguage } from '@/i18n';
import type { ApiError, CreateAccountArchive, Provider } from '@/ipc/types';

/** Those to be signed in again where a copy is brought in. */
export function agentsToSignIn(
  account: ProvidersOfAccount | null | undefined,
): readonly Provider[] {
  return account ? providersOf(account).filter((provider) => WHAT_GOES[provider] !== null) : [];
}

/** What of each goes along, and what does not; null for whom the sheet's own list says it all. */
export const WHAT_GOES = {
  claude: null,
  codex: 'accountTransfer.codex.goes',
  antigravity: 'agy.account.copy.goes',
} as const satisfies Record<Provider, string | null>;

/** What the person agreed to: whose worktrees stay behind, and whose sign-in goes along. */
export type Agreed = Partial<
  Pick<
    CreateAccountArchive,
    'withoutCodexWorktrees' | 'withoutAntigravityWorktrees' | 'withAntigravitySignIn'
  >
>;

/** What to agree to where an export stopped to ask; null where it stopped for any other reason. */
export function asksToAgree(error: ApiError | null): keyof Agreed | null {
  if (error?.code === 'codex_worktrees_left_out') return 'withoutCodexWorktrees';
  if (error?.code === 'provider_worktrees_left_out') return 'withoutAntigravityWorktrees';
  if (error?.code === 'provider_sign_in_goes_along') return 'withAntigravitySignIn';
  return null;
}

export const agentNames = (agents: readonly Provider[]): readonly string[] =>
  agents.map(providerName);

/** Their names within a list that has an 「和」 of its own already. */
export function namesInList(t: TFunction, agents: readonly Provider[]): string {
  const names = agentNames(agents);
  return currentLanguage() === 'en' ? joinNames(t, names) : names.join('、');
}
