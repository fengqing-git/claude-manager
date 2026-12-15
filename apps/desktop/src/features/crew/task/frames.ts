/**
 * How the daemon frames what 駕駛員 tells an account's conversation (`crew/engine/frame.rs`): as
 * it does now, and as it did while the role was called lead, which earlier transcripts hold. A
 * plugin's words have marks of their own (`@/features/plugins/pluginWords`).
 */
const FROM_PILOT = ['[Message from your pilot (駕駛員)]', '[Message from your lead (監工)]'];

/** What 駕駛員 told the member, without its frame; null for words of anyone else's. */
export function leadWords(text: string): string | null {
  const frame = FROM_PILOT.find((begins) => text.startsWith(begins));
  return frame === undefined ? null : text.slice(frame.length).trim();
}
