import { useNavigate } from '@tanstack/react-router';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceView } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import styles from './AgyProblemNotice.module.css';
import { agyProblem, ownHost } from './agyModel';
import { appealPageFor } from './appealPage';
import { useAgyWaysOut } from './useAgyWaysOut';

/** Has the background service forget what went wrong, so that conversations open again. */
function TryAgain({ view, label, isMain }: { view: InstanceView; label: string; isMain: boolean }) {
  const { tryAgain, isTrying } = useAgyWaysOut(view.instance.id);
  return (
    <Button
      size="small"
      variant={isMain ? 'primary' : 'secondary'}
      isPending={isTrying}
      onPress={tryAgain}
    >
      {label}
    </Button>
  );
}

/** What keeps an account's Antigravity from working, in whoever's words it was, and the way on. */
export function AgyProblemNotice({
  view,
  onReplaceKey,
}: {
  view: InstanceView;
  /** Leads to where another key is pasted; none where that is open already. */
  onReplaceKey?: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const client = useDaemon();
  const showError = useErrorToast();
  const navigate = useNavigate();
  const dialogs = useDialogs();
  const { openAppeal } = useAgyWaysOut(view.instance.id);
  const problem = agyProblem(view);
  const { id, slot, name } = view.instance;
  if (!problem) return null;
  switch (problem.kind) {
    case 'suspended': {
      const host = ownHost(view);
      const appealPage = appealPageFor(host, problem.appealPage);
      return (
        <InlineError
          title={
            host
              ? t('agy.account.problem.suspendedByHost', { host })
              : t('agy.account.problem.suspended', { name })
          }
          hint={
            <>
              <ServiceSays words={problem.words} by={host ?? 'google'} />
              {t(host ? 'agy.account.problem.untilBack' : 'agy.account.problem.appealOnce')}
            </>
          }
          actions={
            <>
              <TryAgain
                view={view}
                label={t('agy.account.problem.back')}
                isMain={appealPage === null}
              />
              {host && onReplaceKey && (
                <Button size="small" onPress={onReplaceKey}>
                  {t('agy.account.key.replace')}
                </Button>
              )}
              {appealPage !== null && (
                <Button size="small" variant="primary" onPress={() => openAppeal(appealPage)}>
                  {t('agy.account.problem.appeal')}
                </Button>
              )}
            </>
          }
        />
      );
    }
    case 'keyRefused': {
      const host = ownHost(view);
      return (
        <InlineError
          title={
            host
              ? t('agy.account.problem.keyRefusedBy', { host })
              : t('agy.account.problem.keyRefused')
          }
          hint={t('agy.account.problem.keyHint')}
          details={{ code: 'provider_key_refused', message: problem.words }}
          actions={
            onReplaceKey && (
              <Button size="small" variant="primary" onPress={onReplaceKey}>
                {t('agy.account.key.replace')}
              </Button>
            )
          }
        />
      );
    }
    case 'settingsBroken':
      return (
        <InlineError
          title={t('agy.account.problem.settingsBroken')}
          hint={t('agy.account.problem.settingsHint', { file: tildePath(problem.file) })}
          details={{ code: 'provider_settings_broken', message: problem.words ?? problem.file }}
          actions={
            <>
              <Button
                size="small"
                onPress={() =>
                  void client
                    .call('folder.workspace', { instance: id })
                    .then(({ path }) => {
                      dialogs.close();
                      openTerminalTab(slot, 'shell', path);
                      void navigate({ to: '/accounts/$slot', params: { slot } });
                    })
                    .catch((reason: unknown) => showError(reason, { instanceId: id }))
                }
              >
                {t('agy.account.problem.openTerminal')}
              </Button>
              <TryAgain view={view} label={t('errorAction.tryAgain')} isMain />
            </>
          }
        />
      );
  }
}

/** The service's own words, letter for letter: Google's, or whose address a key goes to instead. */
export function ServiceSays({
  words,
  by,
}: {
  words: string;
  /** The host, where it is not Google; null where nobody knows any more. */
  by: 'google' | (string & {}) | null;
}) {
  const { t } = useTranslation();
  const whose = () => {
    if (by === null) return t('agy.account.problem.serviceSays');
    return by === 'google'
      ? t('agy.account.problem.googleSays')
      : t('agy.account.problem.hostSays', { host: by });
  };
  return (
    <span className={styles.says}>
      <span className={styles.whose}>{whose()}</span>
      <q className="selectable" lang="en">
        {words}
      </q>
    </span>
  );
}
