import { CircleSlash, KeyRound, LogIn } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ApiError, ClaudeEngine, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InfoTip } from '@/ui/InfoTip';
import { Spinner } from '@/ui/Spinner';
import { type EngineSignIn, isOver, useEngineSignIn } from './authorizations';
import { EngineDone, EngineOutcome } from './EngineOutcome';
import styles from './EnginePanel.module.css';
import { EngineSteps } from './EngineSteps';
import { ENGINE_GLYPHS } from './engineGlyphs';
import {
  CLAUDE_ENGINES,
  type EngineNeed,
  enginesOf,
  isSignedIn,
  needOf,
  otherEngine,
  resolveEngine,
} from './engineModel';
import { refusedBlock, refusedEngine, refusedNeed } from './engineRefusal';

/** Long enough to read that it went well. */
const DONE_MS = 900;

/**
 * In a conversation's place when the sign-in it would work with is not there yet: whose it is,
 * authorizing or signing in right here without a terminal, and the other engine. Once it can
 * work, the conversation starts by itself.
 */
export function EnginePanel({
  view,
  choice,
  error,
  onReady,
  onUse,
}: {
  view: InstanceView;
  /** The engine chosen for this conversation alone. */
  choice: ClaudeEngine | undefined;
  /** What the start was refused with (`engine_*`). */
  error: ApiError;
  /** Starts the conversation again. */
  onReady: () => void;
  /** Starts it with `engine`, for this conversation alone. */
  onUse: (engine: ClaudeEngine) => void;
}) {
  const { t } = useTranslation();
  const client = useDaemon();
  const { id } = view.instance;
  const engines = enginesOf(view.status);
  const resolved = resolveEngine(engines, choice, view.instance.engine);
  const refused = refusedEngine(error) ?? resolved;
  // Signing in somewhere may change which one it comes to. A conversation taken up may keep one
  // of its own, which only the refusal names.
  const [follows] = useState(refused === resolved);
  const engine = follows ? resolved : refused;
  const need = needOf(engines, engine) ?? refusedNeed(error, engines);
  const cli = useEngineSignIn(id, 'cli');
  const desktop = useEngineSignIn(id, 'desktop');
  const app = useAccountDesktop(id);
  const sides = useBothSides(view);
  const [waitsForApp, setWaitsForApp] = useState(false);

  const signIns: Record<ClaudeEngine, EngineSignIn> = { cli, desktop };
  const shown =
    CLAUDE_ENGINES.find((each) => signIns[each].isRunning) ??
    CLAUDE_ENGINES.find((each) => hasEnded(signIns[each]));
  const done = CLAUDE_ENGINES.find((each) => signIns[each].authorization?.state.kind === 'done');

  // The refusal may be older than what is known now: only a change for the better starts it.
  const isBlocked = needOf(engines, engine) !== null;
  const wasBlocked = useRef(isBlocked);
  const [isFreed, setFreed] = useState(false);
  useEffect(() => {
    if (wasBlocked.current && !isBlocked) setFreed(true);
    wasBlocked.current = isBlocked;
  }, [isBlocked]);
  const goOn = useRef({ onReady, onUse });
  goOn.current = { onReady, onUse };
  const isReady = isFreed || done !== undefined;
  useEffect(() => {
    if (!isReady) return;
    const timer = setTimeout(() => {
      if (done !== undefined && done !== engine) goOn.current.onUse(done);
      else goOn.current.onReady();
    }, DONE_MS);
    return () => clearTimeout(timer);
  }, [isReady, done, engine]);

  // Someone may have signed in inside Linux since it was read.
  const isRunning = view.status.state.kind === 'running';
  useEffect(() => {
    if (isRunning) void client.call('engine.refresh', { instance: id }).catch(() => {});
  }, [client, id, isRunning]);

  const openApp = () => {
    sides.beforeDesktop(() => {
      setWaitsForApp(true);
      app.open();
    });
  };

  const other = otherEngine(engine);
  const otherEmail = engines[other].email;
  const goOnWithOther = isSignedIn(engines[other]) && (
    <Button onPress={() => onUse(other)}>
      {otherEmail && otherEmail !== engines[engine].email
        ? t(other === 'cli' ? 'engine.action.goOnCli' : 'engine.action.goOnDesktop', {
            email: otherEmail,
          })
        : t(other === 'cli' ? 'engine.action.useCli' : 'engine.action.useDesktop')}
    </Button>
  );
  // Nothing anyone signs in to here mends it.
  const block = engine === 'desktop' ? refusedBlock(error) : null;

  let body: ReactNode;
  if (done !== undefined) {
    const state = signIns[done].authorization?.state;
    body = <EngineDone engine={done} email={state?.kind === 'done' ? state.email : undefined} />;
  } else if (shown !== undefined && signIns[shown].isRunning) {
    const { email } = signIns[shown].authorization ?? {};
    body = (
      <div className={styles.progress}>
        <div className={styles.progressHead}>
          <h2 className={styles.title}>
            {t(shown === 'cli' ? 'engine.auth.titleCli' : 'engine.auth.titleDesktop')}
          </h2>
          {email && <Whose engine={shown} email={email} />}
        </div>
        <EngineSteps
          instance={id}
          engine={shown}
          signIn={signIns[shown]}
          onCancel={signIns[shown].cancel}
        />
      </div>
    );
  } else if (shown !== undefined) {
    body = (
      <div className={styles.ended}>
        <EngineOutcome
          instance={id}
          engine={shown}
          signIn={signIns[shown]}
          onOpenDesktop={openApp}
          onCancel={signIns[shown].forget}
        />
      </div>
    );
  } else if (block) {
    body = (
      <>
        <span className={styles.icon} aria-hidden="true">
          <CircleSlash />
        </span>
        <h2 className={styles.title}>{t(`engine.need.blocked.${block}.title`)}</h2>
        <p className={styles.detail}>{t(`engine.need.blocked.${block}.body`)}</p>
        <div className={styles.actions}>
          {goOnWithOther}
          <Button variant="primary" onPress={onReady}>
            {t('engine.action.tryAgain')}
          </Button>
        </div>
      </>
    );
  } else if (need.kind === 'nobody') {
    body = (
      <Nobody
        isAppBusy={app.busy}
        isAppOffered={app.supported}
        isCliStarting={cli.isStarting}
        waitsForApp={waitsForApp}
        onApp={openApp}
        onCli={() => cli.start()}
      />
    );
  } else {
    const isDesktops = engine === 'desktop' && need.kind !== 'signIn';
    body = (
      <>
        <span className={styles.icon} aria-hidden="true">
          {need.kind === 'authorize' ? <KeyRound /> : <LogIn />}
        </span>
        <h2 className={styles.title}>{t(titleOf(need))}</h2>
        {'email' in need && need.email && (
          <div className={styles.whoseLine}>
            <Whose engine={engine} email={need.email} />
            {isDesktops && (
              <InfoTip label={t('engine.need.aboutLabel')}>
                <p>{t('engine.need.aboutAuthorize')}</p>
              </InfoTip>
            )}
          </div>
        )}
        <div className={styles.actions}>
          {goOnWithOther || (
            <Button
              isPending={signIns[other].isStarting}
              onPress={() => (other === 'cli' ? cli.start() : openApp())}
            >
              {t(other === 'cli' ? 'engine.action.signInCli' : 'engine.action.signInDesktop')}
            </Button>
          )}
          {need.kind === 'signIn' && engine === 'desktop' ? (
            <Button variant="primary" isPending={app.busy} onPress={openApp}>
              {t('engine.action.signInDesktop')}
            </Button>
          ) : (
            <Button
              variant="primary"
              autoFocus
              isPending={signIns[engine].isStarting}
              onPress={() => signIns[engine].start()}
            >
              {t(engine === 'cli' ? 'engine.action.signInCli' : 'engine.action.authorize')}
            </Button>
          )}
        </div>
      </>
    );
  }
  return (
    <section className={styles.panel} aria-label={t('engine.need.region')}>
      {body}
    </section>
  );
}

function hasEnded({ authorization, error }: EngineSignIn): boolean {
  if (error) return true;
  if (!authorization || !isOver(authorization.state)) return false;
  return authorization.state.kind !== 'cancelled' && authorization.state.kind !== 'done';
}

function titleOf(need: Exclude<EngineNeed, { kind: 'nobody' }>) {
  switch (need.kind) {
    case 'authorize':
      return need.authorizedAs ? 'engine.need.changed' : 'engine.need.authorize';
    case 'ended':
      return need.engine === 'cli' ? 'engine.need.endedCli' : 'engine.need.endedDesktop';
    case 'signIn':
      return need.engine === 'cli' ? 'engine.need.signInCli' : 'engine.need.signInDesktop';
  }
}

/** Which account it is about. */
function Whose({ engine, email }: { engine: ClaudeEngine; email: string }) {
  const { t } = useTranslation();
  const Glyph = ENGINE_GLYPHS[engine];
  return (
    <p className={styles.whose}>
      <Glyph aria-hidden="true" />
      <span className="visually-hidden">{t(`engine.need.whose.${engine}`)}</span>
      <span className={styles.email}>{email}</span>
    </p>
  );
}

/** Nobody is signed in anywhere: either way to do it. */
function Nobody({
  isAppBusy,
  isAppOffered,
  isCliStarting,
  waitsForApp,
  onApp,
  onCli,
}: {
  isAppBusy: boolean;
  isAppOffered: boolean;
  isCliStarting: boolean;
  waitsForApp: boolean;
  onApp: () => void;
  onCli: () => void;
}) {
  const { t } = useTranslation();
  const ways = [
    ...(isAppOffered ? [{ engine: 'desktop' as const, isBusy: isAppBusy, onPress: onApp }] : []),
    { engine: 'cli' as const, isBusy: isCliStarting, onPress: onCli },
  ];
  return (
    <>
      <span className={styles.icon} aria-hidden="true">
        <LogIn />
      </span>
      <h2 className={styles.title}>{t('engine.need.nobody')}</h2>
      {/* biome-ignore lint/a11y/useSemanticElements: two ways side by side, not a form's fields. */}
      <div role="group" aria-label={t('engine.need.ways')} className={styles.ways}>
        {ways.map(({ engine, isBusy, onPress }) => {
          const Glyph = ENGINE_GLYPHS[engine];
          return (
            <AriaButton
              key={engine}
              className={styles.way}
              isPending={isBusy}
              onPress={onPress}
              aria-describedby={`way-${engine}`}
              aria-label={t(`engine.need.way.${engine}.name`)}
            >
              <span className={styles.wayIcon} aria-hidden="true">
                {isBusy ? <Spinner size="small" /> : <Glyph />}
              </span>
              <span className={styles.wayName}>{t(`engine.need.way.${engine}.name`)}</span>
              <span id={`way-${engine}`} className={styles.wayDetail}>
                {t(`engine.need.way.${engine}.detail`)}
              </span>
            </AriaButton>
          );
        })}
      </div>
      {waitsForApp && (
        <p className={styles.waits} role="status">
          {t('engine.need.waitsForDesktop')}
        </p>
      )}
    </>
  );
}
