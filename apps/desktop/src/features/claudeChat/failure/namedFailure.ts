// A turn that failed for a cause its engine names (`turn_error`'s `kind`, `cm-chat-proto`'s
// `item.rs`), so that nothing has to be read out of anybody's words (`transcript/turnErrors.ts`).
import { appealPageIn } from '@/features/agyAccount/appealPage';
import type { ChatItem } from '../chatModel';

const KINDS = ['suspended', 'key_refused', 'signed_out', 'usage_limit', 'kept_retrying'] as const;
export type NamedFailureKind = (typeof KINDS)[number];

export interface NamedFailure {
  kind: NamedFailureKind;
  /** Where the person can object, when the service named a page of Google's. */
  page: string | null;
  /** The group of models whose quota is used up. */
  group: string | null;
}

/** Null for one whose engine named no cause, or one this version does not know. */
export function namedFailure(item: Extract<ChatItem, { kind: 'notice' }>): NamedFailure | null {
  const { code, params } = item;
  const kind = code === 'turn_error' && KINDS.find((known) => known === params?.kind);
  return kind ? { kind, page: appealPageIn(params?.page), group: params?.group || null } : null;
}
