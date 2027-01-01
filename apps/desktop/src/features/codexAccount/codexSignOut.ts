import type { TFunction } from 'i18next';
import type { SignOut } from '@/features/accounts/settings/providers/SignOutDialog';
import type { InstanceView } from '@/ipc/types';
import { codexStage, codexStatusOf, isOwnService } from './codexModel';

/**
 * Leaving the sign-in Codex works with, by name where it has one; null where there is none to
 * leave, as with a service its own settings name.
 */
export function codexSignOut(t: TFunction, view: InstanceView): SignOut | null {
  const { id: instance } = view.instance;
  const stage = codexStage(view);
  const { signIn } = codexStatusOf(view);
  if ((stage !== 'signedIn' && stage !== 'ended') || isOwnService(signIn)) return null;
  const who = signIn.kind === 'signedIn' || signIn.kind === 'ended' ? signIn.email : undefined;
  return {
    label: t('codex.account.signOut.button'),
    title: t('codex.account.signOut.title'),
    body: who ? t('codex.account.signOut.body', { who }) : t('codex.account.signOut.bodyUnnamed'),
    send: (client) => client.call('codex.signOut', { instance }),
  };
}
