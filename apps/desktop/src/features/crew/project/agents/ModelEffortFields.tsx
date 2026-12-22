import { RefreshCw, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAgentOptions } from '@/ipc/queries';
import type { AgentModel, HostAgentKind } from '@/ipc/types';
import { useDebounced } from '@/lib/useDebounced';
import { IconButton } from '@/ui/IconButton';
import { Select, SelectItem } from '@/ui/Select';
import { effortLabel } from '../../model/effortLabel';
import { asksForModels, isAbsoluteProgram } from './agentForm';
import styles from './ModelEffortFields.module.css';

const DEFAULT = '__default__';
/** How long the program path must rest before the agent is asked for its models. */
const SETTLE_MS = 400;

/**
 * The model and reasoning effort, both picked from what the agent program itself offers (the
 * daemon asks it and keeps the answer a few minutes). 預設 leaves either to the agent. Kinds the
 * daemon cannot ask decide alone, so nothing shows for them.
 */
export function ModelEffortFields({
  kind,
  program,
  codexHome,
  model,
  effort,
  onChange,
}: {
  kind: HostAgentKind;
  program: string;
  /** A Codex agent's own `CODEX_HOME`; empty for the usual one. */
  codexHome: string;
  /** Empty for the agent's default; otherwise an id from the agent's own list. */
  model: string;
  effort: string;
  onChange: (patch: { model?: string; effort?: string }) => void;
}) {
  const { t } = useTranslation();
  const asks = asksForModels(kind);
  const settled = useDebounced(program.trim(), SETTLE_MS);
  // What that home signs in with may offer other models; one half typed is not asked.
  const home = useDebounced(kind === 'codex' ? codexHome.trim() : '', SETTLE_MS);
  const canAsk = asks && isAbsoluteProgram(settled) && (!home || isAbsoluteProgram(home));
  const options = useAgentOptions({ kind, program: settled, codexHome: home || undefined }, canAsk);
  const [resetFrom, setResetFrom] = useState<string | null>(null);
  if (!asks) return null;

  const isLoading = canAsk && options.isPending;
  const models: AgentModel[] = options.data?.models ?? [];
  const problem =
    options.data?.problem ?? (options.isError ? t('crewLineup.agent.optionsFailed') : undefined);
  const fallback = models.find((candidate) => candidate.isDefault);
  const picked = model ? models.find((candidate) => candidate.id === model) : fallback;
  // A model saved earlier that the agent no longer lists still shows, but can't be picked again.
  const stale = model && !models.some((candidate) => candidate.id === model) ? model : null;
  const efforts = picked?.efforts ?? [];
  const staleEffort = effort && !efforts.includes(effort) ? effort : null;

  const pickModel = (id: string) => {
    const next = id === DEFAULT ? '' : id;
    const target = next ? models.find((candidate) => candidate.id === next) : fallback;
    if (effort && !target?.efforts.includes(effort)) {
      setResetFrom(effort);
      onChange({ model: next, effort: '' });
    } else {
      setResetFrom(null);
      onChange({ model: next });
    }
  };

  const modelHint = isLoading
    ? t('crewLineup.agent.modelLoading')
    : problem
      ? undefined
      : (picked?.description ?? t('crewLineup.agent.modelFromAgent'));
  const effortHint = resetFrom
    ? t('crewLineup.agent.effortReset', { effort: effortLabel(resetFrom, t) })
    : effort
      ? t('crewLineup.agent.effortValue', { value: effort })
      : picked && efforts.length === 0
        ? t('crewLineup.agent.effortNone')
        : t('crewLineup.agent.effortDefaultHint');

  return (
    <div className={styles.block}>
      <div className={styles.row}>
        <Select<string>
          label={t('crewLineup.agent.model')}
          description={modelHint}
          value={model || DEFAULT}
          onChange={pickModel}
          disabledKeys={stale ? [stale] : []}
          isDisabled={isLoading}
        >
          <SelectItem id={DEFAULT}>
            {fallback
              ? t('crewLineup.agent.defaultNamed', { label: fallback.label })
              : t('crewLineup.agent.effortDefault')}
          </SelectItem>
          {models.map((candidate) => (
            <SelectItem
              key={candidate.id}
              id={candidate.id}
              textValue={candidate.label}
              description={candidate.description}
            >
              {candidate.label}
            </SelectItem>
          ))}
          {stale && <SelectItem id={stale}>{stale}</SelectItem>}
        </Select>
        <Select<string>
          label={t('crewLineup.agent.effort')}
          description={effortHint}
          value={effort || DEFAULT}
          onChange={(next) => {
            setResetFrom(null);
            onChange({ effort: next === DEFAULT ? '' : next });
          }}
          disabledKeys={staleEffort ? [staleEffort] : []}
          isDisabled={isLoading}
        >
          <SelectItem id={DEFAULT}>
            {picked?.defaultEffort
              ? t('crewLineup.agent.defaultNamed', {
                  label: effortLabel(picked.defaultEffort, t),
                })
              : t('crewLineup.agent.effortDefault')}
          </SelectItem>
          {efforts.map((level) => (
            <SelectItem key={level} id={level} detail={level} textValue={effortLabel(level, t)}>
              {effortLabel(level, t)}
            </SelectItem>
          ))}
          {staleEffort && (
            <SelectItem id={staleEffort} detail={staleEffort}>
              {effortLabel(staleEffort, t)}
            </SelectItem>
          )}
        </Select>
        <span className={styles.refresh}>
          <IconButton
            label={t('crewLineup.agent.refreshModels')}
            icon={<RefreshCw />}
            size="small"
            isDisabled={!canAsk}
            isPending={options.isRefreshing}
            onPress={() => void options.refresh().catch(() => {})}
          />
        </span>
      </div>
      {problem && (
        <p className={styles.problem} role="note">
          <TriangleAlert aria-hidden="true" />
          <span>{t('crewLineup.agent.optionsProblem', { problem })}</span>
        </p>
      )}
    </div>
  );
}
