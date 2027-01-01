import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { InstanceView } from '@/ipc/types';
import { SettingsPart } from '@/ui/SettingsPart';
import { AboutAgy } from './AboutAgy';
import { AgySignInWays, type Unfolded } from './AgySignInWays';
import { agyStatusOf, canSignIn } from './agyModel';
import type { AgySignInFlow } from './useAgySignIn';

/** Whose sign-in Antigravity works with, and signing in right there. */
export function AgySignInPart({
  view,
  signIn,
  action,
  opensAt,
  onUnfold,
}: {
  view: InstanceView;
  signIn: AgySignInFlow;
  action?: ReactNode;
  opensAt?: 'key' | undefined;
  onUnfold?: (unfolded: Unfolded | null) => void;
}) {
  const { t } = useTranslation();
  const footer = () => {
    if (!canSignIn(view)) return t('agy.account.later');
    const isLeftBehind = agyStatusOf(view).signIn.kind === 'leftBehind';
    return isLeftBehind ? t('agy.account.leftBehind') : undefined;
  };
  return (
    <SettingsPart
      title={t('accountSettings.provider.signIn')}
      info={<AboutAgy />}
      action={action}
      footer={footer()}
    >
      <AgySignInWays view={view} signIn={signIn} opensAt={opensAt} onUnfold={onUnfold} />
    </SettingsPart>
  );
}
