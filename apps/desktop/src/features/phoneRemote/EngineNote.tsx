import { CirclePause, FlaskConical } from 'lucide-react';
import { useEffect, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatEngine } from '@/features/settings/sections/useChatEngine';
import { Button } from '@/ui/Button';
import { joinSentences, Sentences } from '@/ui/KeepNames';
import { announce } from '@/ui/LiveRegion';
import { SettingsRow } from '@/ui/SettingsGroup';
import { showToast } from '@/ui/Toast';
import styles from './EngineNote.module.css';

type ChatEngine = ReturnType<typeof useChatEngine>;

export interface EngineNoteProps {
  /** Phone remote control is on. */
  isEnabled: boolean;
  /** It is being turned on: the system is verifying the person. */
  isTurningOn: boolean;
}

/** Phones still wait for the new engine: it is known to be off, or the server paused it. */
function isNeeded(engine: ChatEngine): boolean {
  return engine.hasPreferences && engine.isKnown && !engine.isOn;
}

/** What the note says: what to do, then one paragraph on what that changes and where else. */
function useWords(engine: ChatEngine) {
  const { t } = useTranslation();
  const title = t(engine.isPaused ? 'settings.phone.engine.paused' : 'settings.phone.engine.off');
  const lines = engine.isPaused
    ? [t('settings.phone.engine.pausedHint')]
    : [t('settings.phone.engine.offHint'), t('settings.phone.engine.offWhere')];
  return { title, lines, spoken: `${title} ${joinSentences(lines)}` };
}

/**
 * The note itself: off by the person's choice or the build, one button turns the engine on as
 * 「設定 › 進階」 does; paused by the server, it only says so.
 */
function EngineCard({ engine }: { engine: ChatEngine }) {
  const { t } = useTranslation();
  const { title, lines } = useWords(engine);
  const titleId = useId();
  const hintId = useId();
  const turnOn = () =>
    engine.turn(true, () =>
      showToast({
        title: t('settings.phone.engine.turnedOn'),
        description: t('settings.phone.engine.turnedOnHint'),
        tone: 'success',
      }),
    );
  return (
    <div className={styles.note} data-tone={engine.isPaused ? 'warn' : 'info'}>
      <span className={styles.icon} aria-hidden="true">
        {engine.isPaused ? <CirclePause /> : <FlaskConical />}
      </span>
      {/* The space isn't drawn between grid items, but keeps the two apart when read out. */}
      <span className={styles.text}>
        <span id={titleId} className={styles.title}>
          {title}
        </span>{' '}
        <span id={hintId} className={styles.hint}>
          <Sentences lines={lines} />
        </span>
      </span>
      {!engine.isPaused && (
        <span className={styles.actions}>
          <Button
            size="small"
            aria-describedby={`${titleId} ${hintId}`}
            isPending={engine.isPending}
            onPress={turnOn}
          >
            {t('settings.phone.engine.turnOn')}
          </Button>
        </span>
      )}
    </div>
  );
}

/**
 * Under 「手機遙控」: phones start conversations and send messages only on the new conversation
 * engine (`stage2.md`, 已決定 1), so while it is off this says so. Nothing turns the engine on by
 * itself.
 */
export function EngineNote({ isEnabled, isTurningOn }: EngineNoteProps) {
  const engine = useChatEngine();
  const { spoken } = useWords(engine);
  const wasEnabled = useRef(isEnabled);
  const isShown = (isEnabled || isTurningOn) && isNeeded(engine);

  // Just turned on, this is what comes next: said once, as the switch settles.
  useEffect(() => {
    const isTurnedOn = isEnabled && !wasEnabled.current;
    wasEnabled.current = isEnabled;
    if (isTurnedOn && isShown) announce(spoken);
  }, [isEnabled, isShown, spoken]);

  if (!isShown) return null;
  return (
    <SettingsRow className={styles.row}>
      <EngineCard engine={engine} />
    </SettingsRow>
  );
}

/**
 * On the page that says a phone was added: the same note as under 「手機遙控」, so the person
 * learns before the phone tries that it cannot start conversations or send yet, and can turn the
 * engine on from there.
 */
export function PairedEngineNote({ className }: { className?: string }) {
  const engine = useChatEngine();
  if (!isNeeded(engine)) return null;
  return (
    <div className={className}>
      <EngineCard engine={engine} />
    </div>
  );
}
