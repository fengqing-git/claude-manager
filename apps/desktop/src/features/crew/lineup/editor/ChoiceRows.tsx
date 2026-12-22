import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isMain, isOlder } from '@/features/claudeChat/modelCatalog';
import { useAsOpened } from '@/features/claudeChat/models/useAsOpened';
import type { CrewMember } from '@/ipc/types';
import { Select, SelectItem, SelectSection } from '@/ui/Select';
import { effortLabel } from '../../model/effortLabel';
import type { MemberPatch } from '../edits/memberPatch';
import {
  type Choices,
  effortsFor,
  type ModelChoice,
  modelName,
  patchForModel,
  tiersFor,
} from '../model/choices';
import { STANDARD_TIER, tierLabel } from '../model/tiers';
import styles from './MainPanel.module.css';
import { SpeedControl } from './SpeedControl';
import { useCardChoices } from './useCardChoices';

// No model and no effort is called so.
const DEFAULT = ':default';
const BY_ID = ':by-id';

function Row({
  label,
  value,
  onChange,
  onOpenChange,
  children,
}: {
  label: string;
  value: string | undefined;
  onChange: (value: string | undefined) => void;
  onOpenChange: (isOpen: boolean) => void;
  /** What there is besides 「預設」. */
  children: ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.row}>
      <span className={styles.rowLabel} aria-hidden="true">
        {label}
      </span>
      <Select<string>
        aria-label={label}
        value={value ?? DEFAULT}
        onChange={(next) => onChange(next === DEFAULT ? undefined : next)}
        onOpenChange={onOpenChange}
        className={styles.select}
      >
        <SelectItem id={DEFAULT}>{t('crewLineup.editor.default')}</SelectItem>
        {children}
      </Select>
    </div>
  );
}

const isBlank = ({ models }: Choices) => models.length === 0;

const modelItem = ({ value, name }: ModelChoice) => (
  <SelectItem key={value} id={value}>
    {name}
  </SelectItem>
);

/** The card's model, effort and speed, as far as who does it has them to choose. */
export function ChoiceRows({
  member,
  onPatch,
  onNameModel,
}: {
  member: CrewMember;
  onPatch: (patch: MemberPatch) => void;
  /** Asks for a model by its id. */
  onNameModel: () => void;
}) {
  const { t } = useTranslation();
  /** A speed the model just chosen does not list. */
  const [lost, setLost] = useState<string | null>(null);
  const { choices: latest, agent, options } = useCardChoices(member);
  // A list that is open stays as it is: nothing moves under the pointer.
  const [isListOpen, setIsListOpen] = useState(false);
  const opened = useAsOpened(latest, isListOpen, isBlank);
  const choices = isListOpen ? opened : latest;
  const { model, effort } = member;
  if (choices.state === 'loading') {
    // As tall as the rows it waits for, so the popover keeps its place when they come.
    return (
      <div className={styles.reading} data-speeds={agent?.kind === 'codex' || undefined}>
        {t('crewLineup.editor.reading')}
      </div>
    );
  }
  const main = choices.models.filter(isMain);
  const older = choices.models.filter(isOlder);
  const efforts = effortsFor(choices, model);
  const tiers = tiersFor(choices, model);
  // What was chosen earlier and is not offered, or was given by its id, still shows.
  const unlisted = choices.models.some((each) => each.value === model) ? undefined : model;
  const unlistedName = unlisted ? modelName(choices, unlisted) : '';
  const levels = effort === undefined || efforts.includes(effort) ? efforts : [...efforts, effort];
  const hasModels = choices.takesAnyModel || choices.models.length > 0 || Boolean(unlisted);
  if (!hasModels && levels.length === 0) return null;
  return (
    <div className={styles.rows}>
      {hasModels && (
        <Row
          label={t('crewLineup.editor.model')}
          value={model}
          onChange={(next) => {
            if (next === BY_ID) {
              onNameModel();
              return;
            }
            const patch = patchForModel(choices, member, next);
            setLost(
              'tier' in patch && member.tier !== undefined && member.tier !== STANDARD_TIER
                ? tierLabel(member.tier, options)
                : null,
            );
            onPatch(patch);
          }}
          onOpenChange={setIsListOpen}
        >
          {main.map(modelItem)}
          {unlisted && (
            <SelectItem id={unlisted} detail={unlistedName === unlisted ? undefined : unlisted}>
              {unlistedName}
            </SelectItem>
          )}
          {older.length > 0 && (
            <SelectSection title={t('chat.model.more')}>{older.map(modelItem)}</SelectSection>
          )}
          {choices.takesAnyModel && (
            <SelectSection>
              <SelectItem id={BY_ID}>{t('chat.model.byId')}</SelectItem>
            </SelectSection>
          )}
        </Row>
      )}
      {levels.length > 0 && (
        <Row
          label={t('crewLineup.editor.effort')}
          value={effort}
          onChange={(next) => onPatch({ effort: next })}
          onOpenChange={setIsListOpen}
        >
          {levels.map((level) => (
            <SelectItem key={level} id={level}>
              {effortLabel(level, t)}
            </SelectItem>
          ))}
        </Row>
      )}
      {tiers.length > 0 && (
        <SpeedControl
          tiers={tiers}
          value={member.tier}
          onChange={(tier) => {
            setLost(null);
            onPatch({ tier });
          }}
        />
      )}
      {lost !== null && (
        <p className={styles.quiet} role="status">
          {t('crewLineup.speed.fellBack', { tier: lost })}
        </p>
      )}
    </div>
  );
}
