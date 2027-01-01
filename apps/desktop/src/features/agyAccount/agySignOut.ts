import type { TFunction } from 'i18next';
import type { SignOut } from '@/features/accounts/settings/providers/SignOutDialog';
import type { InstanceView } from '@/ipc/types';
import { AGY, agyStage, agyStatusOf } from './agyModel';

/** Leaving what Antigravity is signed in with; null where nobody is signed in. */
export function agySignOut(t: TFunction, view: InstanceView): SignOut | null {
  const { id: instance } = view.instance;
  const stage = agyStage(view);
  if (stage !== 'apiKey' && stage !== 'account' && stage !== 'ended') return null;
  const { signIn } = agyStatusOf(view);
  const who = signIn.kind === 'account' || signIn.kind === 'ended' ? signIn.email : undefined;
  return {
    label: t('agy.account.signOut.button'),
    title: t('agy.account.signOut.title'),
    body: who
      ? t('agy.account.signOut.body', { who })
      : t(`agy.account.signOut.${stage === 'apiKey' ? 'bodyKey' : 'bodyUnnamed'}`),
    send: (client) => client.call('provider.signOut', { instance, provider: AGY }),
  };
}
