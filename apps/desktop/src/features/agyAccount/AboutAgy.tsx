import { useTranslation } from 'react-i18next';
import { InfoTip } from '@/ui/InfoTip';

/** What Antigravity is, how it is paid for, and that it is not the one on this computer. */
export function AboutAgy() {
  const { t } = useTranslation();
  return (
    <InfoTip label={t('agy.account.aboutLabel')}>
      <p>{t('agy.account.about.what')}</p>
      <p>{t('agy.account.about.signIn')}</p>
      <p>{t('agy.account.about.onComputer')}</p>
    </InfoTip>
  );
}
