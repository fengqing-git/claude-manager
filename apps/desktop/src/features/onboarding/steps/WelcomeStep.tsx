import { Route, ServerCog, SquareTerminal } from 'lucide-react';
import type { CSSProperties } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { exampleCommands } from '@/features/accounts/accountCommands';
import { useSupportedProviders } from '@/features/claudeChat/engine/useSupportedProviders';
import { providerName } from '@/features/claudeChat/provider';
import type { Provider } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { StepLayout } from '../StepLayout';
import type { useOnboardingFlow } from '../useOnboardingFlow';
import styles from './steps.module.css';

/** Whom it speaks of until the background service says whose agents it runs. */
const UNTIL_KNOWN: readonly Provider[] = ['claude', 'codex'];

export function WelcomeStep({ flow }: { flow: ReturnType<typeof useOnboardingFlow> }) {
  const { t } = useTranslation();
  const format = useFormat();
  const dialogs = useDialogs();
  const supported = useSupportedProviders();
  const providers = supported.length > 1 ? supported : UNTIL_KNOWN;
  const points = [
    { icon: <ServerCog />, text: t('onboarding.welcome.pointLinux') },
    { icon: <Route />, text: t('onboarding.welcome.pointProxy') },
    {
      icon: <SquareTerminal />,
      text: (
        <Trans
          i18nKey="onboarding.welcome.pointCommand"
          values={{
            commands: format.oneOf(
              exampleCommands(providers).map((name) => `<code>${name}</code>`),
            ),
          }}
          components={{ code: <code className={styles.code} /> }}
        />
      ),
    },
  ];
  return (
    <StepLayout
      hero
      icon={
        <span className={styles.mark}>
          {(['blue', 'purple', 'orange'] as const).map((color, index) => (
            <span
              key={color}
              className={styles.tile}
              style={{ '--hue': `var(--hue-${color})`, '--tile-index': index } as CSSProperties}
            />
          ))}
        </span>
      }
      title={t('onboarding.welcome.title', { agents: format.allOf(providers.map(providerName)) })}
      secondary={
        <Button variant="plain" onPress={() => dialogs.open({ kind: 'restoreBackup' })}>
          {t('onboarding.welcome.restore')}
        </Button>
      }
      primary={
        <Button variant="primary" onPress={flow.next}>
          {t('onboarding.welcome.start')}
        </Button>
      }
    >
      <ul className={styles.points}>
        {points.map((point, index) => (
          <li key={String(index)} className={styles.point}>
            <span className={styles.pointIcon} aria-hidden="true">
              {point.icon}
            </span>
            <span>{point.text}</span>
          </li>
        ))}
      </ul>
    </StepLayout>
  );
}
