import { createContext, useContext } from 'react';
import type { AccountSettingsField, AccountSettingsSection } from './accountSettingsSections';

// Kept apart from the sheet: editing the sheet during development must not recreate this
// context, or mounted sections would lose their provider.

type ShowSection = (section: AccountSettingsSection, field?: AccountSettingsField) => void;

interface Navigation {
  show: ShowSection;
  /** The field the section on screen was opened at. */
  field: AccountSettingsField | undefined;
}

export const AccountSettingsNavigation = createContext<Navigation | null>(null);

/** Moves the account settings sheet to another section; null outside the sheet. */
export function useShowAccountSettingsSection(): ShowSection | null {
  return useContext(AccountSettingsNavigation)?.show ?? null;
}

/** Whether someone came for this very field, which then comes into view and takes the focus. */
export function useIsFieldAskedFor(field: AccountSettingsField): boolean {
  return useContext(AccountSettingsNavigation)?.field === field;
}
