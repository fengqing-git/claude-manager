// Claude Code's question in the terminal about a conversation another account started, as the
// desktop frame tells it (`ChatDesktop.accountDialog`, `docs/cross-account.md`).
import type { AccountDialogReason } from '@/ipc/types';
import { isRecord } from '../wireValues';

/** Why the app left the question to the person; one this version does not know reads `unknown`. */
export interface AccountDialog {
  reason: AccountDialogReason;
  /** Whom the conversation belongs to, as Claude Code names them; null when it named nobody. */
  startedAs: string | null;
  /** Whom Claude Code is signed in as. */
  signedInAs: string | null;
  /** The organization of both accounts, for agreeing in Settings; only with `notAgreed`. */
  organization: string | null;
}

const REASONS: readonly AccountDialogReason[] = [
  'notAgreed',
  'otherOrganization',
  'stopped',
  'unknown',
];

const text = (value: unknown): string | null =>
  typeof value === 'string' && value.trim() !== '' ? value.trim() : null;

export function accountDialogOf(value: unknown): AccountDialog | null {
  if (!isRecord(value)) return null;
  const reason = REASONS.find((each) => each === value.reason) ?? 'unknown';
  return {
    reason,
    startedAs: text(value.startedAs),
    signedInAs: text(value.signedInAs),
    organization: reason === 'notAgreed' ? text(value.organization) : null,
  };
}
