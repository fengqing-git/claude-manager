import { Trans, useTranslation } from 'react-i18next';
import { signInKindText } from '@/features/engines/engineText';
import { InfoTip } from '@/ui/InfoTip';

/** What Codex is, whose account and quota it uses, and how to use an API key or a gateway. */
export function AboutCodex() {
  const { t } = useTranslation();
  return (
    <InfoTip label={t('codex.account.aboutLabel')}>
      <p>{t('codex.account.about.what')}</p>
      <p>{t('codex.account.about.login')}</p>
      <p>
        <Trans i18nKey="codex.account.about.key" components={{ code: <code /> }} />
      </p>
      <p>
        <Trans
          i18nKey="codex.account.about.service"
          values={{ shown: signInKindText(t, 'api') }}
          components={{ code: <code /> }}
        />
      </p>
    </InfoTip>
  );
}
