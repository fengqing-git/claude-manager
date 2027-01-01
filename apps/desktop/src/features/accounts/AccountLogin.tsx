import { CircleAlert, CircleUser, KeyRound } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  cliSignInKind,
  desktopSignInOf,
  enginesOf,
  hasTwoEmails,
  isKeyDeclined,
  terminalSignInOf,
} from '@/features/engines/engineModel';
import { engineStateText, engineWho, signInKindText } from '@/features/engines/engineText';
import { currentLanguage } from '@/i18n';
import type { ClaudeEngine, ClaudeEngines, ClaudeSignInKind, InstanceStatus } from '@/ipc/types';
import styles from './AccountLogin.module.css';
import { DesktopAppIcon } from './desktop/desktopIcon';

/**
 * Who an account is signed in as: one line, or one each where 桌面版 is someone else. Where the CLI
 * works without an account it says with what, whomever its files still name.
 */
export function AccountLogin({ status }: { status: InstanceStatus }) {
  const { t } = useTranslation();
  const { signedInAs, signedInFromDesktop, signInEnded } = status;
  const engines = enginesOf(status);
  const kind = cliSignInKind(engines);
  if (hasTwoEmails(engines) || (kind && engines.desktop.email)) {
    return (
      <div className={styles.two}>
        <EngineLogin engines={engines} engine="cli" />
        <EngineLogin engines={engines} engine="desktop" />
      </div>
    );
  }
  if (kind) {
    const said = signInKindText(t, kind);
    return (
      <p className={styles.login} data-signed-in title={said}>
        <CliIcon kind={kind} />
        <span className={styles.email}>{said}</span>
      </p>
    );
  }
  const isUnnamed = !signedInAs && desktopSignInOf(engines) !== undefined;
  const nobody = isUnnamed
    ? t('engine.row.desktop', { email: engineStateText(t, engines, 'desktop').text })
    : t('status.notSignedIn');
  const isDeclined = isKeyDeclined(engines);
  const terminal = terminalSignInOf(engines);
  if (!signedInAs && (terminal || (isDeclined && !signInEnded))) {
    const said = terminal ? t(`engine.terminal.${terminal}`) : nobody;
    const title = explained(said, t(`engine.known.${terminal ? 'terminal' : 'declinedKey'}`));
    return (
      <p className={styles.login} title={title}>
        {isUnnamed && !terminal ? (
          <DesktopAppIcon aria-hidden="true" />
        ) : (
          <CliIcon kind={terminal} />
        )}
        <span className={styles.email} aria-hidden="true">
          {said}
        </span>
        <span className="visually-hidden">{title}</span>
      </p>
    );
  }
  const ended = isDeclined
    ? explained(t('status.signInEnded'), t('engine.known.declinedKey'))
    : t('status.signInEnded');
  return (
    <p
      className={styles.login}
      data-signed-in={signedInAs ? true : undefined}
      data-sign-in-ended={signInEnded ? true : undefined}
      title={
        signInEnded ? ended : signedInFromDesktop ? t('status.signedInFromDesktop') : undefined
      }
    >
      {signInEnded ? (
        <CircleAlert aria-hidden="true" />
      ) : signedInFromDesktop || isUnnamed ? (
        <DesktopAppIcon aria-hidden="true" />
      ) : (
        <CircleUser aria-hidden="true" />
      )}
      <span className={styles.email}>{signedInAs ?? nobody}</span>
      {signedInFromDesktop && (
        <span className="visually-hidden">{t('status.signedInFromDesktop')}</span>
      )}
    </p>
  );
}

/** What a line says, on hover with why it is so and what helps. */
function explained(said: string, why: string): string {
  return `${said}${currentLanguage() === 'en' ? '. ' : '。'}${why}`;
}

/** A key for what works like one; somebody where there is no telling. */
function CliIcon({ kind }: { kind: ClaudeSignInKind | undefined }) {
  const Icon = kind && kind !== 'unsure' ? KeyRound : CircleUser;
  return <Icon aria-hidden="true" />;
}

function EngineLogin({ engines, engine }: { engines: ClaudeEngines; engine: ClaudeEngine }) {
  const { t } = useTranslation();
  const { state } = engines[engine];
  const who = engineWho(t, engines[engine]) ?? '';
  const said = t(`engine.row.${engine}`, { email: who });
  const standing =
    state === 'ready'
      ? said
      : `${said}${t('common.listSeparator')}${engineStateText(t, engines, engine).text}`;
  const title =
    engine === 'cli' && isKeyDeclined(engines)
      ? explained(standing, t('engine.known.declinedKey'))
      : standing;
  return (
    <p className={styles.line} data-ended={state === 'ended' || undefined} title={title}>
      {state === 'ended' ? (
        <CircleAlert aria-hidden="true" />
      ) : engine === 'desktop' ? (
        <DesktopAppIcon aria-hidden="true" />
      ) : (
        <CliIcon kind={cliSignInKind(engines)} />
      )}
      <span className={styles.email} aria-hidden="true">
        {who}
      </span>
      <span className="visually-hidden">{title}</span>
    </p>
  );
}
