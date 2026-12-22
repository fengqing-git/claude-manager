import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isMain, isOlder } from '@/features/claudeChat/modelCatalog';
import { useAsOpened } from '@/features/claudeChat/models/useAsOpened';
import type { CrewMember } from '@/ipc/types';
import { SelectItem, SelectSection } from '@/ui/Select';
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
import { ChoiceRow } from './ChoiceRow';
import { CliRows } from './CliRows';
import styles from './MainPanel.module.css';
import { SpeedControl } from './SpeedControl';
import { useCardChoices } from './useCardChoices';

const BY_ID = ':by-id';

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
  /** Asks for a model by its id, or for one of a catalog CLI's. */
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
  if (agent?.kind === 'cli') {
    return (
      <CliRows member={member} choices={latest} onPatch={onPatch} onShowModels={onNameModel} />
    );
  }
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
        <ChoiceRow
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
          opens="model"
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
        </ChoiceRow>
      )}
      {levels.length > 0 && (
        <ChoiceRow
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
        </ChoiceRow>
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
