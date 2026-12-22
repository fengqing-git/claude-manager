import { ChevronRight } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember } from '@/ipc/types';
import { SelectItem } from '@/ui/Select';
import { effortLabel } from '../../model/effortLabel';
import type { MemberPatch } from '../edits/memberPatch';
import { type Choices, effortsFor, modelName } from '../model/choices';
import { ChoiceRow } from './ChoiceRow';
import styles from './MainPanel.module.css';

/**
 * The model and effort of a card done by an agent CLI from the catalog, as far as it takes them.
 * Its models may be hundreds, or none it can list, so they have a page of their own.
 */
export function CliRows({
  member,
  choices,
  onPatch,
  onShowModels,
}: {
  member: CrewMember;
  choices: Choices;
  onPatch: (patch: MemberPatch) => void;
  onShowModels: () => void;
}) {
  const { t } = useTranslation();
  const { model, effort } = member;
  const efforts = effortsFor(choices, model);
  // What was chosen earlier and is not offered still shows.
  const levels = effort === undefined || efforts.includes(effort) ? efforts : [...efforts, effort];
  const hasModel = choices.takesAnyModel || model !== undefined;
  const isWaiting = levels.length === 0 && model === undefined && choices.needsModel;
  if (!hasModel && levels.length === 0) return null;
  return (
    <div className={styles.rows}>
      {hasModel && (
        <Button className={styles.choiceLink} data-opens="model" onPress={onShowModels}>
          <span className={styles.rowLabel}>{t('crewLineup.editor.model')}</span>
          <span className={styles.rowValue}>
            {model === undefined ? t('crewLineup.editor.default') : modelName(choices, model)}
          </span>
          <ChevronRight className={styles.chevron} aria-hidden="true" />
        </Button>
      )}
      {levels.length > 0 && (
        <ChoiceRow
          label={t('crewLineup.editor.effort')}
          value={effort}
          onChange={(next) => onPatch({ effort: next })}
        >
          {levels.map((level) => (
            <SelectItem key={level} id={level}>
              {effortLabel(level, t)}
            </SelectItem>
          ))}
        </ChoiceRow>
      )}
      {isWaiting && (
        <div className={styles.row}>
          <span className={styles.rowLabel}>{t('crewLineup.editor.effort')}</span>
          <span className={styles.rowValue}>{t('crewLineup.agent.effortNeedsModel')}</span>
        </div>
      )}
    </div>
  );
}
