import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAgentOptions, useHostAgents } from '@/ipc/queries';
import type { CrewMember } from '@/ipc/types';
import { Select, SelectItem } from '@/ui/Select';
import { effortLabel } from '../../model/effortLabel';
import type { MemberPatch } from '../edits/memberPatch';
import { choicesOf, effortsFor, keepsTier, modelName, tiersFor } from '../model/choices';
import { STANDARD_TIER, tierLabel } from '../model/tiers';
import styles from './MainPanel.module.css';
import { SpeedControl } from './SpeedControl';

const DEFAULT = '__default__';

function Row({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string | undefined;
  options: readonly { id: string; label: string }[];
  onChange: (value: string | undefined) => void;
}) {
  const { t } = useTranslation();
  // One chosen earlier that is no longer offered still shows.
  const isKnown = value === undefined || options.some((each) => each.id === value);
  const all = isKnown ? options : [...options, { id: value, label: value }];
  return (
    <div className={styles.row}>
      <span className={styles.rowLabel} aria-hidden="true">
        {label}
      </span>
      <Select<string>
        aria-label={label}
        value={value ?? DEFAULT}
        onChange={(next) => onChange(next === DEFAULT ? undefined : next)}
        className={styles.select}
      >
        <SelectItem id={DEFAULT}>{t('crewLineup.editor.default')}</SelectItem>
        {all.map((each) => (
          <SelectItem key={each.id} id={each.id}>
            {each.label}
          </SelectItem>
        ))}
      </Select>
    </div>
  );
}

/** The card's model, effort and speed, as far as who does it has them to choose. */
export function ChoiceRows({
  member,
  onPatch,
}: {
  member: CrewMember;
  onPatch: (patch: MemberPatch) => void;
}) {
  const { t } = useTranslation();
  /** A speed the model just chosen does not list. */
  const [lost, setLost] = useState<string | null>(null);
  const { data: agents } = useHostAgents();
  const { worker } = member;
  const agent = 'agent' in worker ? agents?.find((each) => each.id === worker.agent) : undefined;
  const options = useAgentOptions(
    agent?.kind ?? 'custom',
    agent?.program ?? '',
    agent !== undefined,
    agent?.codexHome,
  );
  const choices = choicesOf(worker, agent, options);
  const efforts = effortsFor(choices, member.model);
  if (choices.state === 'loading') {
    // As tall as the rows it waits for, so the popover keeps its place when they come.
    return (
      <div className={styles.reading} data-speeds={agent?.kind === 'codex' || undefined}>
        {t('crewLineup.editor.reading')}
      </div>
    );
  }
  const models = choices.models.map(({ value, label }) => ({ id: value, label }));
  if (member.model && !models.some((each) => each.id === member.model)) {
    models.push({ id: member.model, label: modelName(choices, member.model) });
  }
  const tiers = tiersFor(choices, member.model);
  if (models.length === 0 && efforts.length === 0 && !member.effort) return null;
  return (
    <div className={styles.rows}>
      {models.length > 0 && (
        <Row
          label={t('crewLineup.editor.model')}
          value={member.model}
          options={models}
          onChange={(model) => {
            // An effort the new model does not take goes with the old one.
            const keeps =
              member.effort === undefined || effortsFor(choices, model).includes(member.effort);
            const keepsSpeed = keepsTier(choices, model, member.tier);
            setLost(
              keepsSpeed || member.tier === undefined || member.tier === STANDARD_TIER
                ? null
                : tierLabel(member.tier, options.data),
            );
            onPatch({
              model,
              ...(keeps ? {} : { effort: undefined }),
              ...(keepsSpeed ? {} : { tier: undefined }),
            });
          }}
        />
      )}
      {(efforts.length > 0 || member.effort !== undefined) && (
        <Row
          label={t('crewLineup.editor.effort')}
          value={member.effort}
          options={efforts.map((id) => ({ id, label: effortLabel(id, t) }))}
          onChange={(effort) => onPatch({ effort })}
        />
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
