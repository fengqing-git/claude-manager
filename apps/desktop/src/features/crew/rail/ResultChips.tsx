import { ToggleButton, ToggleButtonGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewTaskResult } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import styles from './ResultChips.module.css';
import { RESULTS, type ResultCounts } from './results';

/**
 * What the finished tasks came to, each a chip with its count in a place of its own: press one to
 * list only its tasks, again for every closed one. One with none waits greyed in its place.
 */
export function ResultChips({
  counts,
  value,
  onChange,
}: {
  counts: ResultCounts;
  value: CrewTaskResult | null;
  onChange: (result: CrewTaskResult | null) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    <ToggleButtonGroup
      className={styles.chips}
      aria-label={t('crewRail.results.label')}
      selectionMode="single"
      selectedKeys={value ? [value] : []}
      onSelectionChange={(keys) => {
        const [key] = keys;
        onChange(key === undefined ? null : (key as CrewTaskResult));
      }}
    >
      {RESULTS.map((result) => {
        const name = t(`crewRail.results.${result}`);
        const count = counts[result];
        return (
          <ToggleButton
            key={result}
            id={result}
            className={classNames(styles.chip, styles[result])}
            isDisabled={count === 0 && value !== result}
            aria-label={t('crewRail.results.chip', { name, count })}
          >
            <span className={styles.dot} aria-hidden="true" />
            <span className={styles.name}>{name}</span>
            <span className={styles.count} aria-hidden="true">
              {format.number(count)}
            </span>
          </ToggleButton>
        );
      })}
    </ToggleButtonGroup>
  );
}
