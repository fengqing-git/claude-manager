import { Check, ChevronDown } from 'lucide-react';
import type { Key } from 'react-aria-components';
import { Button, MenuItem, MenuTrigger, Text } from 'react-aria-components';
import { Trans, useTranslation } from 'react-i18next';
import type { TeamCheckWhen } from '@/ipc/types';
import { isMac, isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import { PlainMenu } from '../lineup/PlainMenu';
import {
  type CheckPlace,
  PLACES,
  sortedWhen,
  WHEN_ORDER,
} from '../settings/projects/checkListModel';
import { timeoutChoices } from '../settings/projects/checksAdapter';
import styles from './CheckListPicks.module.css';
import fileStyles from './TeamFile.module.css';

const MINUTE = 60_000;

interface Choice<K extends Key> {
  id: K;
  label: string;
  /** What choosing it means, under its label. */
  hint?: string;
}

/**
 * A blue word in a check's sentence, smaller than the team file's own: a menu of choices, each
 * with what it means under it. Several may be chosen when `isMultiple`, never none.
 */
function ChoicePick<K extends Key>({
  label,
  shown,
  selected,
  choices,
  isMultiple = false,
  isDisabled,
  onChange,
}: {
  label: string;
  shown: string;
  selected: readonly K[];
  choices: readonly Choice<K>[];
  isMultiple?: boolean;
  isDisabled?: boolean;
  onChange: (selected: K[]) => void;
}) {
  const { t } = useTranslation();
  return (
    <MenuTrigger>
      <Button
        className={classNames(fileStyles.pick, styles.pick)}
        isDisabled={isDisabled}
        aria-label={t('teamsSettings.file.pickLabel', { label, value: shown })}
      >
        {shown}
        <ChevronDown aria-hidden="true" />
      </Button>
      <PlainMenu
        aria-label={label}
        placement="bottom start"
        selectionMode={isMultiple ? 'multiple' : 'single'}
        disallowEmptySelection
        selectedKeys={selected}
        className={styles.choiceMenu}
        onSelectionChange={(keys) => {
          if (keys === 'all') return;
          const next = choices.filter((choice) => keys.has(choice.id)).map((choice) => choice.id);
          const isSame =
            next.length === selected.length && next.every((key) => selected.includes(key));
          if (next.length > 0 && !isSame) onChange(next);
        }}
      >
        {choices.map((choice) => (
          <MenuItem
            key={String(choice.id)}
            id={choice.id}
            textValue={choice.label}
            className={styles.choice}
          >
            {({ isSelected }) => (
              <>
                <span className={styles.choiceMark}>
                  {isSelected && <Check aria-hidden="true" />}
                </span>
                <span className={styles.choiceText}>
                  <Text slot="label" className={styles.choiceLabel}>
                    {choice.label}
                  </Text>
                  {choice.hint && (
                    <Text slot="description" className={styles.choiceHint}>
                      {choice.hint}
                    </Text>
                  )}
                </span>
              </>
            )}
          </MenuItem>
        ))}
      </PlainMenu>
    </MenuTrigger>
  );
}

export interface CheckSettings {
  when: TeamCheckWhen[];
  place: CheckPlace;
  timeoutMinutes: number;
}

/** The computers a check may be held to, by their own names. */
const COMPUTER_NAMES: Readonly<Record<'mac' | 'windows', string>> = {
  mac: 'Mac',
  windows: 'Windows',
};

/** A check's platform this computer is not: it will not run here. */
function isElsewhere(place: CheckPlace): boolean {
  return (place === 'mac' && !isMac()) || (place === 'windows' && !isWindows());
}

/** A place's words: its label, and what choosing it means. */
function usePlaceWords() {
  const { t } = useTranslation();
  const key = 'teamsSettings.file.checkList';
  return (place: CheckPlace) =>
    place === 'work' || place === 'linux'
      ? { label: t(`${key}.place.${place}`), hint: t(`${key}.placeHint.${place}`) }
      : {
          label: t(`${key}.place.computer`, { platform: COMPUTER_NAMES[place] }),
          hint: t(`${key}.placeHint.computer`, { platform: COMPUTER_NAMES[place] }),
        };
}

/**
 * When, where and how long a check runs, as one sentence of picks: 「每個任務後在任務執行的地方
 * 執行，每次最多 10 分鐘。」 Each pick says what its choices mean.
 */
export function CheckSentence({
  name,
  value,
  isDisabled,
  onChange,
}: {
  /** The check's name, so each pick says whose setting it is. */
  name: string;
  value: CheckSettings;
  isDisabled?: boolean;
  onChange: (change: Partial<CheckSettings>) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const placeWords = usePlaceWords();
  const key = 'teamsSettings.file.checkList';
  const when = sortedWhen(value.when);
  const whenPick = (
    <ChoicePick
      label={t(`${key}.whenLabel`, { name })}
      shown={when.map((one) => t(`${key}.when.${one}`)).join(t(`${key}.whenSeparator`))}
      selected={when}
      isMultiple
      isDisabled={isDisabled}
      choices={WHEN_ORDER.map((id) => ({
        id,
        label: t(`${key}.when.${id}`),
        hint: t(`${key}.whenHint.${id}`),
      }))}
      onChange={(next) => onChange({ when: sortedWhen(next) })}
    />
  );
  const placePick = (
    <ChoicePick
      label={t(`${key}.placeLabel`, { name })}
      shown={placeWords(value.place).label}
      selected={[value.place]}
      isDisabled={isDisabled}
      choices={PLACES.map((id) => ({ id, ...placeWords(id) }))}
      onChange={([place]) => place && onChange({ place })}
    />
  );
  const limitPick = (
    <ChoicePick
      label={t(`${key}.limitLabel`, { name })}
      shown={format.duration(value.timeoutMinutes * MINUTE)}
      selected={[value.timeoutMinutes]}
      isDisabled={isDisabled}
      choices={timeoutChoices(value.timeoutMinutes).map((id) => ({
        id,
        label: format.duration(id * MINUTE),
      }))}
      onChange={([timeoutMinutes]) => timeoutMinutes && onChange({ timeoutMinutes })}
    />
  );
  return (
    <p className={styles.sentence}>
      <Trans
        i18nKey={`${key}.sentence`}
        components={{ when: whenPick, place: placePick, limit: limitPick }}
      />
      {isElsewhere(value.place) && (
        <span className={styles.elsewhere}>
          {t(`${key}.notHere`, {
            platform: COMPUTER_NAMES[value.place as keyof typeof COMPUTER_NAMES],
          })}
        </span>
      )}
    </p>
  );
}
