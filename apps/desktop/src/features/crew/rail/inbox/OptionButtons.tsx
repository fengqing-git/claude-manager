import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import styles from './OptionButtons.module.css';

/** The answers offered, one press each; the one the asker would take is marked. */
export function OptionButtons({
  label,
  options,
  recommended,
  running,
  onPick,
}: {
  /** What the group of answers is, for a screen reader. */
  label: string;
  options: readonly string[];
  recommended?: string | undefined;
  /** The answer being sent, or another action of the card. */
  running: string | null;
  onPick: (option: string) => void;
}) {
  const { t } = useTranslation();
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset holds form fields; these are buttons.
    <div className={styles.options} role="group" aria-label={label}>
      {options.map((option) => (
        <Button
          key={option}
          className={styles.option}
          data-recommended={option === recommended || undefined}
          isPending={running === option}
          isDisabled={running !== null && running !== option}
          onPress={() => onPick(option)}
        >
          {running === option && <Spinner size="small" />}
          <span className={styles.words}>{option}</span>
          {option === recommended && (
            <span className={styles.recommended}>{t('crewRail.tray.recommended')}</span>
          )}
        </Button>
      ))}
    </div>
  );
}
