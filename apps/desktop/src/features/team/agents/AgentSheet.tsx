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
import { AgentGlyph } from '../AgentGlyph';
import { kindLabel } from '../agentKind';
import styles from './AgentSheet.module.css';
import {
  type AgentDraft,
  agentProblems,
  defaultName,
  draftOf,
  EMPTY_DRAFT,
  toNewAgent,
} from './agentForm';
import { CountField } from './CountField';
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
    <SettingsGroup title={t('team.agentSheet.detected')}>
      {detected.isPending && <SettingsRow label={t('team.agentSheet.detecting')} />}
      {detected.data?.length === 0 && (
        <SettingsRow
          label={<span className={styles.quiet}>{t('team.agentSheet.noneDetected')}</span>}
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
              })
            }
          >
            {isAdded(found) ? t('team.agentSheet.added') : t('team.agentSheet.addDetected')}
          </Button>
        </SettingsRow>
      ))}
    </SettingsGroup>
  );
}

/**
 * Adds an agent on this computer, found on PATH or registered by hand, or changes one. It says
 * once, calmly, what an agent may do.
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
  const set = (patch: Partial<AgentDraft>) => {
    setRefusal(null);
    setDraft((current) => ({ ...current, ...patch }));
  };
  const save = () => {
    setIsChecked(true);
    setRefusal(null);
    if (Object.keys(agentProblems(draft)).length > 0) return;
    const fields = toNewAgent(draft);
    if (agent) update.mutate({ agent: agent.id, ...fields });
    else add.mutate(fields);
  };
  const error = (field: keyof AgentDraft) => {
    const problem = problems[field];
    return problem ? t(`team.agentSheet.${problem}`) : undefined;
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
        agent ? t('team.agentSheet.editTitle', { name: agent.name }) : t('team.agentSheet.addTitle')
      }
      description={t('team.agents.agentsHint')}
      footer={() => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" isPending={add.isPending || update.isPending} onPress={save}>
            {agent ? t('team.agentSheet.save') : t('team.agentSheet.addButton')}
          </Button>
        </>
      )}
    >
      <div className={styles.body}>
        {!agent && <Detected registered={registered ?? []} />}
        <SettingsGroup title={agent ? undefined : t('team.agentSheet.manual')}>
          <div className={styles.form}>
            {!agent && (
              <Select<string>
                label={t('team.agentSheet.kind')}
                description={draft.kind === 'cli' ? t('team.agentSheet.cliHint') : undefined}
                value={choiceOf(draft)}
                onChange={choose}
              >
                {ADAPTERS.map((kind) => (
                  <SelectItem key={kind} id={kind} icon={<AgentGlyph kind={kind} size="tiny" />}>
                    {t(`team.agents.kind.${kind}`)}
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
                  {t('team.agents.kind.custom')}
                </SelectItem>
              </Select>
            )}
            <TextField
              label={t('team.agentSheet.name')}
              value={draft.name}
              onChange={(name) => set({ name })}
              errorMessage={error('name')}
            />
            <TextField
              label={t('team.agentSheet.program')}
              description={t('team.agentSheet.programHint')}
              isMono
              value={draft.program}
              onChange={(program) => set({ program })}
              errorMessage={error('program')}
            />
            {draft.kind === 'custom' && (
              <TextField
                label={t('team.agentSheet.args')}
                description={t('team.agentSheet.argsHint')}
                isMono
                value={draft.args}
                onChange={(args) => set({ args })}
                errorMessage={error('args')}
              />
            )}
            <ModelEffortFields
              kind={draft.kind}
              program={draft.program}
              model={draft.model}
              effort={draft.effort}
              onChange={set}
            />
            <CountField
              label={t('team.agentSheet.concurrency')}
              description={t('team.agentSheet.concurrencyHint')}
              value={draft.concurrency}
              onChange={(concurrency) => set({ concurrency })}
              errorMessage={error('concurrency')}
            />
            {refusal && <ErrorNotice error={refusal} title={t('team.agentSheet.refused')} />}
          </div>
        </SettingsGroup>
      </div>
    </Sheet>
  );
}
