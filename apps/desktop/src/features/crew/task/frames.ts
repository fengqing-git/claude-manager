/** How the daemon frames what 監工 tells an account's conversation (`crew/engine/frame.rs`). */
const FROM_LEAD = '[Message from your lead (監工)]';

/** What 監工 told the member, without its frame; null for words of anyone else's. */
export function leadWords(text: string): string | null {
  return text.startsWith(FROM_LEAD) ? text.slice(FROM_LEAD.length).trim() : null;
}
