import { RefreshCw, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAgentOptions } from '@/ipc/queries';
import type { AgentCli, AgentModel } from '@/ipc/types';
import { useDebounced } from '@/lib/useDebounced';
import { ComboBox } from '@/ui/ComboBox';
import { IconButton } from '@/ui/IconButton';
import { Select, SelectItem } from '@/ui/Select';
import { TextField } from '@/ui/TextField';
import { areUsual, cliEfforts, findModels, takesEffort } from '../../model/cliModel';
import { effortLabel } from '../../model/effortLabel';
import { isAbsoluteProgram } from './agentForm';
import styles from './ModelEffortFields.module.css';

const DEFAULT = ':default';
const MORE = ':more';
/** How long the program path must rest before the CLI is asked for its models. */
const SETTLE_MS = 400;
const NO_MODELS: readonly AgentModel[] = [];

/** A model by its name, its id beside it; by its id alone when the CLI gives no name. */
const modelItem = ({ id, label }: AgentModel) => {
  const exact = <span className={styles.id}>{id}</span>;
  const isNamed = label !== id;
  return (
    <SelectItem key={id} id={id} textValue={id} detail={isNamed ? exact : undefined}>
      {isNamed ? label : exact}
    </SelectItem>
  );
};

/**
 * The model and reasoning effort of an agent CLI from the catalog, as far as it takes them. The
 * model is typed as the CLI itself takes it, or picked where the CLI can list its own; empty
 * leaves either to the CLI's own setting.
 */
export function CliModelFields({
  cli,
  program,
  model,
  effort,
  errorMessage,
  onChange,
}: {
  cli: AgentCli;
  program: string;
  /** Empty for the CLI's own setting. */
  model: string;
  effort: string;
  /** Why the model cannot be saved. */
  errorMessage: string | undefined;
  onChange: (patch: { model?: string; effort?: string }) => void;
}) {
  const { t } = useTranslation();
  const settled = useDebounced(program.trim(), SETTLE_MS);
  const canAsk = cli.listsModels === true && isAbsoluteProgram(settled);
  const options = useAgentOptions({ kind: 'cli', cli: cli.id, program: settled }, canAsk);
  // What was typed since the list opened narrows it; opened otherwise, all of it shows.
  const [query, setQuery] = useState('');
  const [resetFrom, setResetFrom] = useState<string | null>(null);
  const models = options.data?.models ?? NO_MODELS;
  const problem =
    options.data?.problem ?? (options.isError ? t('crewLineup.agent.optionsFailed') : undefined);
  const isLoading = canAsk && options.isPending;
  const typed = model.trim();
  const named = models.find(({ id }) => id === typed);
  const efforts = cliEfforts(cli, models, typed);
  // Without the model it goes with, an effort waits: it is back once there is one.
  const isWaiting = cli.effortNeedsModel === true && typed === '';
  const staleEffort = effort && !isWaiting && !efforts.includes(effort) ? effort : null;
  const { shown, more } = findModels(models, query);

  const typeModel = (next: string) => {
    setResetFrom(null);
    onChange({ model: next });
  };
  const pickModel = (id: string) => {
    setQuery('');
    if (effort && !cliEfforts(cli, models, id).includes(effort)) {
      setResetFrom(effort);
      onChange({ model: id, effort: '' });
    } else {
      typeModel(id);
    }
  };

  const modelHint = isLoading
    ? t('crewLineup.agent.modelLoading')
    : named && named.label !== named.id
      ? named.label
      : models.length > 0
        ? t('crewLineup.agent.modelPick')
        : t('crewLineup.agent.modelType', { name: cli.name });
  const effortHint = resetFrom
    ? t('crewLineup.agent.effortReset', { effort: effortLabel(resetFrom, t) })
    : isWaiting
      ? t('crewLineup.agent.effortNeedsModel')
      : effort
        ? areUsual(cli, efforts)
          ? t('crewLineup.agent.effortVaries')
          : t('crewLineup.agent.effortValue', { value: effort })
        : named && efforts.length === 0
          ? t('crewLineup.agent.effortNone')
          : t('crewLineup.agent.effortDefaultHint');
  const field = {
    label: t('crewLineup.agent.model'),
    description: errorMessage ? undefined : modelHint,
    errorMessage,
    placeholder: t('crewLineup.agent.effortDefault'),
    className: styles.model,
  };

  if (!cli.takesModel && !takesEffort(cli)) return null;
  return (
    <div className={styles.block}>
      <div className={styles.cliRow}>
        {cli.takesModel &&
          (cli.listsModels ? (
            <ComboBox<AgentModel>
              {...field}
              allowsCustomValue
              // Without any it is a plain field: nothing opens, and what is typed stands.
              items={shown.length > 0 ? shown : undefined}
              disabledKeys={[MORE]}
              inputValue={model}
              onInputChange={(next) => {
                setQuery(next);
                typeModel(next);
              }}
              // An id being typed on is not chosen yet, though it may be another's beginning.
              selectedKey={query === '' ? (named?.id ?? null) : null}
              onSelectionChange={(key) => {
                if (key !== null) pickModel(String(key));
              }}
              onOpenChange={(isOpen, trigger) => {
                if (!isOpen || trigger !== 'input') setQuery('');
              }}
            >
              {shown.map(modelItem)}
              {more > 0 && (
                <SelectItem id={MORE}>
                  {t('crewLineup.agent.modelMore', { count: more })}
                </SelectItem>
              )}
            </ComboBox>
          ) : (
            <TextField
              {...field}
              isMono
              value={model}
              onChange={typeModel}
              autoComplete="off"
              autoCorrect="off"
              spellCheck="false"
            />
          ))}
        {takesEffort(cli) && (
          <Select<string>
            label={t('crewLineup.agent.effort')}
            description={effortHint}
            className={styles.effort}
            isDisabled={efforts.length === 0 && staleEffort === null}
            value={isWaiting ? DEFAULT : effort || DEFAULT}
            onChange={(next) => {
              setResetFrom(null);
              onChange({ effort: next === DEFAULT ? '' : next });
            }}
            disabledKeys={staleEffort ? [staleEffort] : []}
          >
            <SelectItem id={DEFAULT}>{t('crewLineup.agent.effortDefault')}</SelectItem>
            {(staleEffort ? [...efforts, staleEffort] : efforts).map((level) => (
              <SelectItem key={level} id={level} detail={level} textValue={effortLabel(level, t)}>
                {effortLabel(level, t)}
              </SelectItem>
            ))}
          </Select>
        )}
        {cli.listsModels && (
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
        )}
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
