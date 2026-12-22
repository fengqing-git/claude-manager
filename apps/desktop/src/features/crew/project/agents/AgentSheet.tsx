import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { shortPath } from '@/features/mcp/mcpServer';
import { toApiError } from '@/ipc/errors';
import { useAgentMutation } from '@/ipc/mutations';
import { useAgentCatalog, useDetectedAgents, useHostAgents } from '@/ipc/queries';
import type { AgentCli, ApiError, DetectedHostAgent, HostAgent, HostAgentKind } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { AgentGlyph } from '../../people/AgentGlyph';
import { kindLabel } from '../../people/agentKind';
import styles from './AgentSheet.module.css';
import {
  type AgentDraft,
  agentProblems,
  defaultName,
  draftOf,
  EMPTY_DRAFT,
  takenBy,
  toAgentUpdate,
  toNewAgent,
} from './agentForm';
import { CliModelFields } from './CliModelFields';
import { CodexHomeField } from './CodexHomeField';
import { ModelEffortFields } from './ModelEffortFields';

/** The kinds Claude Manager has an adapter for, listed before the catalog's CLIs. */
const ADAPTERS: readonly HostAgentKind[] = ['codex', 'claude_code', 'gemini', 'antigravity'];
const CLI_PREFIX = 'cli:';

/** One choice in the kind menu: a kind, or `cli:<id>` for a catalog CLI. */
function choiceOf(draft: Pick<AgentDraft, 'kind' | 'cli'>): string {
  return draft.kind === 'cli' ? `${CLI_PREFIX}${draft.cli}` : draft.kind;
}

/** Programs found on PATH, each added in one click under a name of its own. */
function Detected({ registered }: { registered: readonly HostAgent[] }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const detected = useDetectedAgents(true);
  const add = useAgentMutation('team.addAgent', { onError: (error) => showError(error) });
  const taken = registered.map((agent) => agent.name);
  const isAdded = (found: DetectedHostAgent) =>
    registered.some((agent) => agent.program === found.program);
  return (
    <SettingsGroup title={t('crewLineup.agent.detected')}>
      {detected.isPending && <SettingsRow label={t('crewLineup.agent.detecting')} />}
      {detected.data?.length === 0 && (
        <SettingsRow
          label={<span className={styles.quiet}>{t('crewLineup.agent.noneDetected')}</span>}
        />
      )}
      {detected.data?.map((found) => (
        <SettingsRow
          key={found.program}
          label={
            <span className={styles.found}>
              <AgentGlyph kind={found.kind} cli={found.cli} />
              {kindLabel(found, t)}
            </span>
          }
          description={[shortPath(found.program), found.version].filter(Boolean).join(' · ')}
        >
          <Button
            size="small"
            isDisabled={isAdded(found)}
            isPending={add.isPending && add.variables?.program === found.program}
            onPress={() =>
              add.mutate({
                name: defaultName(found, taken, t),
                kind: found.kind,
                cli: found.cli?.id ?? null,
                program: found.program,
                args: [],
                model: null,
                effort: null,
                concurrency: 1,
                codexHome: null,
              })
            }
          >
            {isAdded(found) ? t('crewLineup.agent.added') : t('crewLineup.agent.addDetected')}
          </Button>
        </SettingsRow>
      ))}
    </SettingsGroup>
  );
}

/**
 * Adds an agent on this computer, found on PATH or registered by hand, or changes one. It says
 * once, calmly, what an agent may do. How many tasks it runs at once is each card's own.
 */
export function AgentSheet({ agent, ...props }: ModalProps & { agent?: HostAgent }) {
  const { t } = useTranslation();
  const { data: registered } = useHostAgents();
  const { data: catalog } = useAgentCatalog();
  const [draft, setDraft] = useState<AgentDraft>(agent ? draftOf(agent) : EMPTY_DRAFT);
  const [isChecked, setIsChecked] = useState(false);
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const close = () => props.onOpenChange(false);
  const refuse = (error: unknown) => setRefusal(toApiError(error));
  const add = useAgentMutation('team.addAgent', { onSuccess: close, onError: refuse });
  const update = useAgentMutation('team.updateAgent', { onSuccess: close, onError: refuse });
  const problems = isChecked ? agentProblems(draft) : {};
  const cli =
    draft.kind === 'cli'
      ? (catalog?.find((entry) => entry.id === draft.cli) ?? agent?.cli)
      : undefined;
  const set = (patch: Partial<AgentDraft>) => {
    setRefusal(null);
    setDraft((current) => ({ ...current, ...patch }));
  };
  const save = () => {
    setIsChecked(true);
    setRefusal(null);
    const taken = takenBy(cli, draft);
    if (Object.keys(agentProblems(taken)).length > 0) return;
    if (agent) update.mutate(toAgentUpdate(agent, taken));
    else add.mutate(toNewAgent(taken));
  };
  const error = (field: keyof AgentDraft) => {
    const problem = problems[field];
    if (problem === 'homeAbsolute') return t('crewPanels.agent.homeAbsolute');
    return problem ? t(`crewLineup.agent.${problem}`) : undefined;
  };
  const choose = (choice: string) => {
    const cli: AgentCli | undefined = choice.startsWith(CLI_PREFIX)
      ? catalog?.find((entry) => `${CLI_PREFIX}${entry.id}` === choice)
      : undefined;
    const kind: HostAgentKind = cli ? 'cli' : (choice as HostAgentKind);
    set({
      kind,
      cli: cli?.id ?? '',
      // Another kind offers other models: both go back to the agent's default.
      model: '',
      effort: '',
      name:
        draft.name ||
        defaultName(
          { kind, cli },
          (registered ?? []).map((entry) => entry.name),
          t,
        ),
    });
  };

  return (
    <Sheet
      {...props}
      size="medium"
      title={
        agent
          ? t('crewLineup.agent.editTitle', { name: agent.name })
          : t('crewLineup.agent.addTitle')
      }
      description={t('crewLineup.agent.hint')}
      footer={() => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" isPending={add.isPending || update.isPending} onPress={save}>
            {agent ? t('crewLineup.agent.save') : t('crewLineup.agent.addButton')}
          </Button>
        </>
      )}
    >
      <div className={styles.body}>
        {!agent && <Detected registered={registered ?? []} />}
        <SettingsGroup title={agent ? undefined : t('crewLineup.agent.manual')}>
          <div className={styles.form}>
            {!agent && (
              <Select<string>
                label={t('crewLineup.agent.kind')}
                description={
                  cli &&
                  t(cli.takesModel ? 'crewLineup.agent.cliHintModel' : 'crewLineup.agent.cliHint')
                }
                value={choiceOf(draft)}
                onChange={choose}
              >
                {ADAPTERS.map((kind) => (
                  <SelectItem key={kind} id={kind} icon={<AgentGlyph kind={kind} size="tiny" />}>
                    {t(`crewLineup.agentKind.${kind}`)}
                  </SelectItem>
                ))}
                {(catalog ?? []).map((cli) => (
                  <SelectItem
                    key={cli.id}
                    id={`${CLI_PREFIX}${cli.id}`}
                    icon={<AgentGlyph kind="cli" cli={cli} size="tiny" />}
                  >
                    {cli.name}
                  </SelectItem>
                ))}
                <SelectItem id="custom" icon={<AgentGlyph kind={null} size="tiny" />}>
                  {t('crewLineup.agentKind.custom')}
                </SelectItem>
              </Select>
            )}
            <TextField
              label={t('crewLineup.agent.name')}
              value={draft.name}
              onChange={(name) => set({ name })}
              errorMessage={error('name')}
            />
            <TextField
              label={t('crewLineup.agent.program')}
              description={t('crewLineup.agent.programHint')}
              isMono
              value={draft.program}
              onChange={(program) => set({ program })}
              errorMessage={error('program')}
            />
            {draft.kind === 'custom' && (
              <TextField
                label={t('crewLineup.agent.args')}
                description={t('crewLineup.agent.argsHint')}
                isMono
                value={draft.args}
                onChange={(args) => set({ args })}
                errorMessage={error('args')}
              />
            )}
            {cli ? (
              <CliModelFields
                cli={cli}
                program={draft.program}
                model={draft.model}
                effort={draft.effort}
                errorMessage={error('model')}
                onChange={set}
              />
            ) : (
              <ModelEffortFields
                kind={draft.kind}
                program={draft.program}
                codexHome={draft.codexHome}
                model={draft.model}
                effort={draft.effort}
                onChange={set}
              />
            )}
            {draft.kind === 'codex' && (
              <CodexHomeField
                value={draft.codexHome}
                onChange={(codexHome) => set({ codexHome })}
                errorMessage={error('codexHome')}
              />
            )}
            {refusal && <ErrorNotice error={refusal} title={t('crewLineup.agent.refused')} />}
          </div>
        </SettingsGroup>
      </div>
    </Sheet>
  );
}
