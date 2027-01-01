import { CircleSlash, KeyRound, LogIn } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { currentLanguage } from '@/i18n';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ApiError, ClaudeEngine, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InfoTip } from '@/ui/InfoTip';
import { type EngineSignIn, isOver, useEngineSignIn } from './authorizations';
import { EngineDone, EngineOutcome } from './EngineOutcome';
import styles from './EnginePanel.module.css';
import { EngineSteps } from './EngineSteps';
import { type EngineWay, EngineWays } from './EngineWays';
import { ENGINE_GLYPHS } from './engineGlyphs';
import {
  CLAUDE_ENGINES,
  desktopSignInOf,
  type EngineNeed,
  enginesOf,
  isKeyDeclined,
  isSignedIn,
  needOf,
  otherEngine,
  resolveEngine,
  terminalSignInOf,
} from './engineModel';
import { refusedBlock, refusedEngine, refusedNeed } from './engineRefusal';
import { openDesktopText, signInTitle } from './engineText';
import { useAskInPlace, useSignInPlace } from './offers/inPlace';
import { useOfferOf } from './offers/openOffers';
import { FREED, useGoingOn } from './useGoingOn';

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
  const { id, name } = view.instance;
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
  const offer = useOfferOf(id);
  const isCliOut = !isSignedIn(engines.cli);
  useAskInPlace(id, isCliOut || engine === 'desktop' || isSignedIn(engines.desktop));

  const signIns: Record<ClaudeEngine, EngineSignIn> = { cli, desktop };
  const shown =
    CLAUDE_ENGINES.find((each) => signIns[each].isRunning) ??
    CLAUDE_ENGINES.find((each) => hasEnded(signIns[each]));
  useSignInPlace(id, shown !== undefined);
  // Made somewhere else, one for the other engine does not move this conversation to it.
  const done = CLAUDE_ENGINES.find(
    (each) =>
      signIns[each].authorization?.state.kind === 'done' &&
      (each === engine || signIns[each].isOwn),
  );

  // The refusal may be older than what is known now: only a change for the better starts it.
  const isBlocked = needOf(engines, engine) !== null;
  const wasBlocked = useRef(isBlocked);
  const [isFreed, setFreed] = useState(false);
  useEffect(() => {
    if (wasBlocked.current && !isBlocked) setFreed(true);
    wasBlocked.current = isBlocked;
  }, [isBlocked]);
  const signedIn = done && signIns[done].authorization?.id;
  const { wasAsked, isGoing, goOn, goOnWith } = useGoingOn({
    reason: signedIn ?? (isFreed ? FREED : null),
    engine: done ?? engine,
    error,
    start: (chosen) => (chosen === engine ? onReady() : onUse(chosen)),
  });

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
  // Signed out of the CLI, with Claude Desktop's account ready to use: that one is the way on. The
  // keyboard stays with the sign-in: a key meant for a message must not change the account.
  const isOtherFirst = engine === 'cli' && isCliOut && engines.desktop.state === 'ready';
  const goOnWithOther = isSignedIn(engines[other]) && (
    <Button variant={isOtherFirst ? 'primary' : 'secondary'} onPress={() => goOnWith(other)}>
      {otherEmail && otherEmail !== engines[engine].email
        ? t(other === 'cli' ? 'engine.action.goOnCli' : 'engine.action.goOnDesktop', {
            email: otherEmail,
          })
        : t(other === 'cli' ? 'engine.action.useCli' : 'engine.action.useDesktop')}
    </Button>
  );
  // Nothing anyone signs in to here mends it.
  const block = engine === 'desktop' ? refusedBlock(error) : null;
  const cliWay: EngineWay = {
    engine: 'cli',
    name: t('engine.need.way.cli.name'),
    detail: t('engine.need.way.cli.detail'),
    isBusy: cli.isStarting && !cli.isUnnamed,
    onPress: () => cli.start(),
  };
  const known = desktopSignInOf(engines);
  const whatIsKnown = known && <p className={styles.detail}>{t(`engine.known.${known}`)}</p>;
  const terminal = terminalSignInOf(engines);
  const isDeclined = isKeyDeclined(engines);
  const whyNoKeyWorks = (terminal || isDeclined) && (
    <p className={styles.detail}>
      {terminal ? (
        <>
          {t(`engine.terminal.${terminal}`)}
          {currentLanguage() === 'en' ? '. ' : '。'}
          {t('engine.known.terminal')}
        </>
      ) : (
        t('engine.known.declinedKey')
      )}
    </p>
  );
  // Signed out of the CLI, Claude Desktop's account comes first, whichever was refused.
  const appNeed = isCliOut && isSignedIn(engines.desktop) ? needOf(engines, 'desktop') : null;

  const ready = done ?? (wasAsked && !isBlocked ? engine : undefined);

  let body: ReactNode;
  if (ready !== undefined) {
    const { authorization, isUnnamed } = signIns[ready];
    const state = authorization?.state;
    const email = state?.kind === 'done' ? state.email : engines[ready].email;
    body = (
      <>
        <EngineDone engine={ready} isUnnamed={isUnnamed} email={email} />
        {wasAsked && (
          <div className={styles.goOn}>
            <Button variant="primary" isPending={isGoing} onPress={goOn}>
              {t('common.continue')}
            </Button>
          </div>
        )}
      </>
    );
  } else if (shown !== undefined && signIns[shown].isRunning) {
    const { authorization, isUnnamed } = signIns[shown];
    const { email } = authorization ?? {};
    body = (
      <div className={styles.progress}>
        <div className={styles.progressHead}>
          <h2 className={styles.title}>{signInTitle(t, shown, name, isUnnamed)}</h2>
          {shown === 'cli' && isUnnamed ? (
            <p className={styles.hint}>{t('engine.auth.confirmWho')}</p>
          ) : (
            email && <Whose engine={shown} email={email} />
          )}
        </div>
        <EngineSteps engine={shown} signIn={signIns[shown]} onCancel={signIns[shown].cancel} />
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
  } else if (isCliOut && offer && !offer.email) {
    // Claude Desktop may have had an account before; nobody knows that this is the same one.
    const justSignedIn: EngineWay = {
      engine: 'desktop',
      name: t('engine.need.way.justSignedIn.name'),
      detail: t('engine.need.way.justSignedIn.detail'),
      isBusy: cli.isStarting && cli.isUnnamed,
      onPress: () => cli.start({ isUnnamed: true }),
    };
    body = (
      <>
        <span className={styles.icon} aria-hidden="true">
          <KeyRound />
        </span>
        <h2 className={styles.title}>{t('engine.need.authorize')}</h2>
        <EngineWays isRanked ways={[justSignedIn, cliWay]} />
      </>
    );
  } else if (need.kind === 'nobody') {
    const appWay: EngineWay = {
      engine: 'desktop',
      name: t('engine.need.way.desktop.name'),
      detail: t('engine.need.way.desktop.detail'),
      isBusy: app.busy,
      onPress: openApp,
    };
    body = (
      <>
        <span className={styles.icon} aria-hidden="true">
          <LogIn />
        </span>
        <h2 className={styles.title}>
          {t(known || whyNoKeyWorks ? 'engine.need.unusable' : 'engine.need.nobody')}
        </h2>
        {whatIsKnown}
        {whyNoKeyWorks}
        <EngineWays ways={app.supported ? [appWay, cliWay] : [cliWay]} />
        {waitsForApp && (
          <p className={styles.waits} role="status">
            {t('engine.need.waitsForDesktop')}
          </p>
        )}
      </>
    );
  } else if (appNeed && appNeed.kind !== 'nobody') {
    const appsAccount: EngineWay = {
      engine: 'desktop',
      name: t('engine.need.way.desktopAccount'),
      detail: engines.desktop.email ?? t('engine.noEmail'),
      isBusy: desktop.isStarting,
      onPress: () => desktop.start(),
    };
    body = (
      <>
        <span className={styles.icon} aria-hidden="true">
          <KeyRound />
        </span>
        <div className={styles.withTip}>
          <h2 className={styles.title}>{t(titleOf(appNeed))}</h2>
          <InfoTip label={t('engine.need.aboutLabel')}>
            <p>{t('engine.need.aboutAuthorize')}</p>
          </InfoTip>
        </div>
        <EngineWays isRanked ways={[appsAccount, cliWay]} />
      </>
    );
  } else {
    const isDesktops = engine === 'desktop' && need.kind !== 'signIn';
    const isUnnamed = engine === 'desktop' && need.kind === 'signIn' && known !== undefined;
    const signInHere = (
      <Button
        variant={isOtherFirst ? 'secondary' : 'primary'}
        autoFocus
        isPending={signIns[engine].isStarting}
        onPress={() => signIns[engine].start()}
      >
        {t(engine === 'cli' ? 'engine.action.signInCli' : 'engine.action.authorize')}
      </Button>
    );
    body = (
      <>
        <span className={styles.icon} aria-hidden="true">
          {need.kind === 'authorize' ? <KeyRound /> : <LogIn />}
        </span>
        <h2 className={styles.title}>
          {t(isUnnamed ? 'engine.need.unusableDesktop' : titleOf(need))}
        </h2>
        {isUnnamed && whatIsKnown}
        {engine === 'cli' && whyNoKeyWorks}
        {'email' in need && need.email && (
          <div className={styles.withTip}>
            <Whose engine={engine} email={need.email} />
            {isDesktops && (
              <InfoTip label={t('engine.need.aboutLabel')}>
                <p>{t('engine.need.aboutAuthorize')}</p>
              </InfoTip>
            )}
          </div>
        )}
        <div className={styles.actions}>
          {isOtherFirst && signInHere}
          {goOnWithOther || (
            <Button
              isPending={signIns[other].isStarting}
              onPress={() => (other === 'cli' ? cli.start() : openApp())}
            >
              {other === 'cli' ? t('engine.action.signInCli') : openDesktopText(t, engines)}
            </Button>
          )}
          {need.kind === 'signIn' && engine === 'desktop' ? (
            <Button variant="primary" isPending={app.busy} onPress={openApp}>
              {openDesktopText(t, engines)}
            </Button>
          ) : (
            !isOtherFirst && signInHere
          )}
        </div>
      </>
    );
  }
  // Signed in to while the panel was not here to go on by itself, say.
  const mayWork = !isBlocked && !isFreed && ready === undefined && shown === undefined && !block;
  return (
    <section className={styles.panel} aria-label={t('engine.need.region')}>
      {body}
      {mayWork && (
        <div className={styles.goOn}>
          <Button isPending={isGoing} onPress={goOn}>
            {t('engine.action.tryAgain')}
          </Button>
        </div>
      )}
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
