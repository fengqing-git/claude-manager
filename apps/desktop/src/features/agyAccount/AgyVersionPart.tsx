import { useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { useAskedForPart } from '@/features/accounts/settings/providers/useAskedForPart';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { currentLanguage } from '@/i18n';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation, useInstanceMutation } from '@/ipc/mutations';
import type { ApiError, InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { ProgressBar } from '@/ui/ProgressBar';
import { SettingsRow } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import styles from './AgyVersionPart.module.css';
import { AGY, agyStage, agyStatusOf, isComingUp } from './agyModel';
import { othersText } from './agyText';

/** Why the program that is installed does not run, and another try. */
function StartFailure({ view, error }: { view: InstanceView; error: ApiError }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const { id } = view.instance;
  const tryAgain = useDaemonMutation('provider.refresh', {
    onError: (reason) => showError(reason, { instanceId: id }),
  });
  const isRunning = view.status.state.kind === 'running';
  // What a try came to is forgotten once the next one begins: each that comes to nothing changes
  // the title again, for the eye and for a screen reader. Its going back is not read out.
  const isStillDown = tryAgain.data?.setup.kind === 'failed';
  return (
    <div role="alert" aria-live={tryAgain.isPending ? 'off' : 'assertive'}>
      <InlineError
        title={t(`agy.account.setup.${isStillDown ? 'stillNotStarted' : 'notStarted'}`)}
        hint={isRunning ? undefined : t('agy.account.setup.triesOnStart')}
        details={{ code: error.code, message: error.message, detail: error.params?.detail }}
        actions={
          isRunning && (
            <Button
              size="small"
              variant="primary"
              isPending={tryAgain.isPending}
              onPress={() => tryAgain.mutate({ instance: id, provider: AGY })}
            >
              {t('errorAction.tryAgain')}
            </Button>
          )
        }
      />
    </div>
  );
}

/**
 * Which Antigravity is installed, and how that goes until it is there. An installation that
 * failed, or a program that does not run, says so here, with what helps.
 */
export function AgyVersionPart({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const actions = useAccountActions(view);
  const again = useInstanceMutation('instance.addProvider');
  const part = useAskedForPart(AGY, 'version');
  const { id } = view.instance;
  const stage = agyStage(view);
  const { setup, version, signIn: known } = agyStatusOf(view);
  // Waiting for an account that runs is only the moment before it begins.
  const isPreparing = stage === 'waiting' && isComingUp(view);
  const isInstalling = stage === 'installing' || isPreparing;
  const isWaiting = stage === 'waiting' && !isInstalling;
  const percent = setup.kind === 'installing' ? setup.percent : undefined;
  const meanwhile = othersText(t, view, 'agy.account.setup.meanwhile');
  if (!version && !isInstalling && !isWaiting && setup.kind !== 'failed') return null;
  return (
    <SettingsPart ref={part} title={t('accountSettings.provider.version')}>
      {isWaiting && (
        <SettingsRow
          label={t('agy.account.setup.waiting')}
          description={t(
            `agy.account.setup.${known.kind === 'leftBehind' ? 'thenSignIn' : 'nextStart'}`,
          )}
        >
          <Button size="small" isDisabled={!actions.canStart} onPress={actions.startSandbox}>
            {t('agy.account.setup.startNow')}
          </Button>
        </SettingsRow>
      )}
      <Collapse isOpen={isInstalling}>
        <SettingsRow>
          <div className={styles.progress}>
            <p className={styles.doing}>
              <span>{t(`agy.account.setup.${isPreparing ? 'preparing' : 'installing'}`)}</span>
              {percent !== undefined && (
                <span className={styles.percent} aria-hidden="true">
                  {percent}%
                </span>
              )}
            </p>
            <ProgressBar
              aria-label={t('agy.account.setup.progress')}
              value={percent}
              isIndeterminate={percent === undefined}
            />
            {meanwhile && <p className={styles.meanwhile}>{meanwhile}</p>}
          </div>
        </SettingsRow>
      </Collapse>
      <Collapse isOpen={setup.kind === 'failed'}>
        <div className={styles.failure}>
          {setup.kind === 'failed' &&
            (stage === 'down' ? (
              <StartFailure view={view} error={setup.error} />
            ) : (
              <div role="alert">
                <InlineError
                  title={t('agy.account.setup.failed')}
                  hint={
                    setup.error.code === 'provider_not_installed'
                      ? undefined
                      : describeAccountError(setup.error, view, currentLanguage()).hint
                  }
                  details={{
                    code: setup.error.code,
                    message: setup.error.message,
                    detail: setup.error.params?.detail,
                  }}
                  actions={
                    <Button
                      size="small"
                      variant="primary"
                      isPending={again.isPending}
                      onPress={() => again.mutate({ instance: id, provider: AGY })}
                    >
                      {t('agy.account.setup.again')}
                    </Button>
                  }
                />
              </div>
            ))}
          {again.error && <ErrorNotice error={toApiError(again.error)} instanceId={id} />}
        </div>
      </Collapse>
      {version && (
        <SettingsRow label={t('accountSettings.claudeVersion.installed')}>
          <span className={styles.installed}>{version}</span>
        </SettingsRow>
      )}
    </SettingsPart>
  );
}
