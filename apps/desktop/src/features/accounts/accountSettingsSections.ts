/** Sections of the account settings sheet, in display order. */
export const ACCOUNT_SETTINGS_SECTIONS = [
  'general',
  'personalization',
  'connection',
  'localServices',
  'linux',
  'hardware',
  'ports',
  'conversations',
  'folders',
  'transfer',
] as const;

export type AccountSettingsSection = (typeof ACCOUNT_SETTINGS_SECTIONS)[number];
