import { createContext, useContext } from 'react';
import type { AccountSettingsSection } from './accountSettingsSections';

// Kept apart from the sheet: editing the sheet during development must not recreate this
// context, or mounted sections would lose their provider.

type ShowSection = (section: AccountSettingsSection) => void;

export const AccountSettingsNavigation = createContext<ShowSection | null>(null);

/** Moves the account settings sheet to another section; null outside the sheet. */
export function useShowAccountSettingsSection(): ShowSection | null {
  return useContext(AccountSettingsNavigation);
}
