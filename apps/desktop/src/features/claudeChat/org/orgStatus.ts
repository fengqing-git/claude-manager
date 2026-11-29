// What a chat tab knows about an organization's hold on its session: where the `cm` plugin sits
// among Claude Code's plugins, and so whether prompts reach the view or wait in the terminal.

export type PluginTier = 'prepend' | 'user' | 'append' | 'builtin';
export type MarketplaceState = 'installed' | 'current' | 'repaired' | 'unavailable';
export type AttentionReason = 'question' | 'plan' | 'permission' | 'elicitation';

export interface OrgStatus {
  pluginVersion: string | null;
  tier: PluginTier | null;
  isManaged: boolean | null;
  marketplace: MarketplaceState | null;
  /** False when the organization seats the plugin, so `--plugin-dir` was not passed. */
  usesPluginDir: boolean;
  /** A prompt went to the terminal because this plugin's hook was skipped. */
  hasSkippedPrompt: boolean;
}

/** Claude Code is waiting in the terminal for something the view did not get. */
export interface Attention {
  reason: AttentionReason;
  message: string;
  /** A card nobody answered in time moved to the terminal's own dialog. */
  isExpired?: true;
}

/** The person allowed a request in the view, and the organization's hooks decided otherwise. */
export interface Settled {
  outcome: 'denied' | 'ask';
  reason: string;
}

export const EMPTY_ORG_STATUS: OrgStatus = {
  pluginVersion: null,
  tier: null,
  isManaged: null,
  marketplace: null,
  usesPluginDir: true,
  hasSkippedPrompt: false,
};

/** The plugin sits in the user tier of an organization-managed session: prompts go to the terminal. */
export function needsOrgSetup(org: OrgStatus): boolean {
  return org.tier === 'user' && (org.isManaged === true || org.hasSkippedPrompt);
}

/** The organization seats the plugin ahead of its security plugin. */
export function isSeatedByOrg(org: OrgStatus): boolean {
  return org.tier === 'prepend' || org.tier === 'append';
}
