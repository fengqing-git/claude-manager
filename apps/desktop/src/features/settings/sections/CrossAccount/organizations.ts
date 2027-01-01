import type { CrossAccountConsent, Instance, InstanceView } from '@/ipc/types';

/** An email signed in to an organization, with the accounts signed in as it. */
export interface OrganizationLogin {
  email: string;
  accounts: Pick<Instance, 'id' | 'name' | 'color' | 'avatar'>[];
}

/** An organization the accounts' sign-ins belong to, as Claude Code recorded it. */
export interface Organization {
  id: string;
  /** Null when Claude Code recorded no name. */
  name: string | null;
  logins: OrganizationLogin[];
  consent: CrossAccountConsent | null;
}

/**
 * The organizations of every account's two sign-ins, in the accounts' order: each email once per
 * organization, and none for a key, which belongs to nobody. An agreement for an organization no
 * account names any more is listed too, so that it can still be taken back.
 */
export function organizationsOf(
  views: readonly InstanceView[],
  consents: readonly CrossAccountConsent[],
): Organization[] {
  const byId = new Map<string, Organization>();
  const consentOf = (id: string) => consents.find((each) => each.organization === id) ?? null;
  for (const { instance, status } of views) {
    if (!status.engines) continue;
    const { cli, desktop } = status.engines;
    for (const { email, organization, signInKind } of [cli, desktop]) {
      if (!email || !organization || signInKind) continue;
      let entry = byId.get(organization.id);
      if (!entry) {
        entry = {
          id: organization.id,
          name: null,
          logins: [],
          consent: consentOf(organization.id),
        };
        byId.set(organization.id, entry);
      }
      entry.name ??= organization.name?.trim() || null;
      const key = email.toLowerCase();
      let login = entry.logins.find((each) => each.email.toLowerCase() === key);
      if (!login) {
        login = { email, accounts: [] };
        entry.logins.push(login);
      }
      if (!login.accounts.some((account) => account.id === instance.id)) {
        login.accounts.push(instance);
      }
    }
  }
  for (const consent of consents) {
    if (!byId.has(consent.organization)) {
      byId.set(consent.organization, { id: consent.organization, name: null, logins: [], consent });
    }
  }
  return [...byId.values()];
}

/** Two emails at least can hand a conversation to each other; an agreement can always be undone. */
export function hasSwitch(organization: Organization): boolean {
  return organization.logins.length > 1 || organization.consent !== null;
}
