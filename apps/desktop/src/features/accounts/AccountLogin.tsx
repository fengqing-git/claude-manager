import { CircleAlert, CircleUser } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { enginesOf, hasTwoEmails } from '@/features/engines/engineModel';
import { engineStateText } from '@/features/engines/engineText';
import type { ClaudeEngine, ClaudeEngines, InstanceStatus } from '@/ipc/types';
import styles from './AccountLogin.module.css';
import { DesktopAppIcon } from './desktop/desktopIcon';

/** Who an account is signed in as: one line, or one each where 桌面版 is someone else. */
export function AccountLogin({ status }: { status: InstanceStatus }) {
  const { t } = useTranslation();
  const { signedInAs, signedInFromDesktop, signInEnded } = status;
  const engines = enginesOf(status);
  if (hasTwoEmails(engines)) {
    return (
      <div className={styles.two}>
        <EngineLogin engines={engines} engine="cli" />
        <EngineLogin engines={engines} engine="desktop" />
      </div>
    );
  }
  return (
    <p
      className={styles.login}
      data-signed-in={signedInAs ? true : undefined}
      data-sign-in-ended={signInEnded ? true : undefined}
      title={
        signInEnded
          ? t('status.signInEnded')
          : signedInFromDesktop
            ? t('status.signedInFromDesktop')
            : undefined
      }
    >
      {signInEnded ? (
        <CircleAlert aria-hidden="true" />
      ) : signedInFromDesktop ? (
        <DesktopAppIcon aria-hidden="true" />
      ) : (
        <CircleUser aria-hidden="true" />
      )}
      <span className={styles.email}>{signedInAs ?? t('status.notSignedIn')}</span>
      {signedInFromDesktop && (
        <span className="visually-hidden">{t('status.signedInFromDesktop')}</span>
      )}
    </p>
  );
}

function EngineLogin({ engines, engine }: { engines: ClaudeEngines; engine: ClaudeEngine }) {
  const { t } = useTranslation();
  const { state, email = '' } = engines[engine];
  const said = t(`engine.row.${engine}`, { email });
  const title =
    state === 'ready'
      ? said
      : `${said}${t('common.listSeparator')}${engineStateText(t, engines, engine).text}`;
  return (
    <p className={styles.line} data-ended={state === 'ended' || undefined} title={title}>
      {state === 'ended' ? (
        <CircleAlert aria-hidden="true" />
      ) : engine === 'desktop' ? (
        <DesktopAppIcon aria-hidden="true" />
      ) : (
        <CircleUser aria-hidden="true" />
      )}
      <span className={styles.email} aria-hidden="true">
        {email}
      </span>
      <span className="visually-hidden">{title}</span>
    </p>
  );
}
