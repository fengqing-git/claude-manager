import { ChevronDown } from 'lucide-react';
import type { Key } from 'react-aria-components';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PlainItem, PlainMenu } from '../lineup/PlainMenu';
import styles from './TeamFile.module.css';

export interface PickOption<K extends Key> {
  id: K;
  label: string;
}

/**
 * The blue words in a rule's sentence: what the rule does now, and a small menu of what else it
 * may do. Its name says which rule it sets, so it reads well out of its sentence too.
 */
export function SentencePick<K extends Key>({
  label,
  value,
  options,
  onChange,
  isDisabled,
}: {
  /** What the pick sets, as a screen reader hears it before the value. */
  label: string;
  value: K;
  options: readonly PickOption<K>[];
  onChange: (value: K) => void;
  isDisabled?: boolean;
}) {
  const { t } = useTranslation();
  const current = options.find((option) => option.id === value)?.label ?? String(value);
  return (
    <MenuTrigger>
      <Button
        className={styles.pick}
        isDisabled={isDisabled}
        aria-label={t('teamsSettings.file.pickLabel', { label, value: current })}
      >
        {current}
        <ChevronDown aria-hidden="true" />
      </Button>
      <PlainMenu
        aria-label={label}
        placement="bottom start"
        selectionMode="single"
        disallowEmptySelection
        selectedKeys={[value]}
        onSelectionChange={(keys) => {
          if (keys === 'all') return;
          const [next] = [...keys];
          const found = options.find((option) => option.id === next);
          if (found && found.id !== value) onChange(found.id);
        }}
      >
        {options.map((option) => (
          <PlainItem key={String(option.id)} id={option.id}>
            {option.label}
          </PlainItem>
        ))}
      </PlainMenu>
    </MenuTrigger>
  );
}

/** A rule that is always so: said quietly, with 「固定」 where a pick would be. */
export function FixedChip() {
  const { t } = useTranslation();
  return (
    <span className={styles.fixed}>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <rect x="5.5" y="10.5" width="13" height="9" rx="2" />
        <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5" />
      </svg>
      {t('teamsSettings.file.fixed')}
    </span>
  );
}
