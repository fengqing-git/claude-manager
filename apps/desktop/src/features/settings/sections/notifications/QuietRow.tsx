import { Moon } from 'lucide-react';
import { useId, useLayoutEffect, useRef } from 'react';
import { Group } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import shared from '@/features/settings/sections/settings.module.css';
import { joinedCjk } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { SettingsRow } from '@/ui/SettingsGroup';
import styles from './QuietRow.module.css';
import { useIsBeforeMorning, useQuietEnd, useSetQuiet } from './useQuiet';

/**
 * 「勿擾」: how long nothing pops up for, or until when with the way out. It goes back by itself
 * when the time is over, and keyboard focus stays in the row whenever its buttons change.
 */
export function QuietRow({ quietUntil }: { quietUntil: string | null }) {
  const { t } = useTranslation();
  const format = useFormat();
  const setQuiet = useSetQuiet();
  const end = useQuietEnd(quietUntil);
  const isBeforeMorning = useIsBeforeMorning();
  const labelId = useId();
  const noteId = useId();
  const untilId = useId();
  const firstButton = useRef<HTMLButtonElement>(null);
  const hasFocus = useRef(false);
  const isQuiet = end !== null;
  const wasQuiet = useRef(isQuiet);

  useLayoutEffect(() => {
    if (wasQuiet.current === isQuiet) return;
    wasQuiet.current = isQuiet;
    if (hasFocus.current) firstButton.current?.focus();
  }, [isQuiet]);

  return (
    <SettingsRow
      label={t('settings.notifications.quiet.label')}
      labelId={labelId}
      description={t('settings.notifications.quiet.note')}
      descriptionId={noteId}
      className={styles.row}
    >
      <Group
        key={isQuiet ? 'quiet' : 'choices'}
        aria-labelledby={labelId}
        aria-describedby={noteId}
        className={styles.controls}
        onFocus={() => {
          hasFocus.current = true;
        }}
        onBlur={(event) => {
          // A window that went behind another keeps its focused element for when it is back.
          hasFocus.current = event.target === document.activeElement;
        }}
      >
        {isQuiet ? (
          <>
            <span id={untilId} className={classNames(shared.value, styles.until)}>
              <Moon aria-hidden="true" />
              {joinedCjk(t('settings.notifications.quiet.until', { time: format.clock(end) }))}
            </span>
            <Button
              ref={firstButton}
              size="small"
              aria-label={t('settings.notifications.quiet.endLabel')}
              aria-describedby={untilId}
              onPress={() => setQuiet.mutate({})}
            >
              {t('settings.notifications.quiet.end')}
            </Button>
          </>
        ) : (
          <>
            <Button
              ref={firstButton}
              size="small"
              onPress={() => setQuiet.mutate({ until: 'hour' })}
            >
              {t('settings.notifications.quiet.hour')}
            </Button>
            <Button size="small" onPress={() => setQuiet.mutate({ until: 'morning' })}>
              {t(
                isBeforeMorning
                  ? 'settings.notifications.quiet.thisMorning'
                  : 'settings.notifications.quiet.morning',
              )}
            </Button>
          </>
        )}
      </Group>
    </SettingsRow>
  );
}
