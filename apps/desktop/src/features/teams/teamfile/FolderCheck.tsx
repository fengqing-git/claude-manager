import { useQueryClient } from '@tanstack/react-query';
import { Pencil, Plus, X } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Button, Input, TextArea, TextField } from 'react-aria-components';
import { Trans, useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { Team, TeamsProject } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { byteLength } from '../settings/limits';
import {
  joinSteps,
  type PreparedStep,
  prepareStep,
  type StepRefusal,
  stepsOf,
} from '../settings/projects/checkSteps';
import {
  DEFAULT_TIMEOUT_MINUTES,
  MAX_COMMAND_BYTES,
  timeoutChoices,
  useSetCheck,
} from '../settings/projects/checksAdapter';
import { escapedValues } from '../transValues';
import { type FlushResult, usePendingEdit } from './pendingEdits';
import { SentencePick } from './SentencePick';
import styles from './TeamFile.module.css';

const MINUTE = 60_000;

/**
 * Puts `content` where a sentence's tag is: `<Trans>` hands a tag's element the words between its
 * tags as children, so what it shows comes in another prop.
 */
function Slot({ content }: { content: ReactNode }) {
  return <>{content}</>;
}

/** What is being typed: a new step, one step in place, or the whole command. */
type Editing =
  | { kind: 'add'; text: string }
  | { kind: 'step'; index: number; text: string }
  | { kind: 'whole'; text: string };

type Problem = { reason: StepRefusal } | { reason: 'tooLong'; bytes: number };

/** Typed exactly as given: no quote or spelling substitution touches a command. */
const PLAIN_TYPING = {
  spellCheck: false,
  autoCorrect: 'off',
  autoCapitalize: 'off',
  autoComplete: 'off',
} as const;

/**
 * One folder's check, as the sentence the team file reads: its steps as monospace chips — each
 * one editable in place and removable — a 「＋」 for another, and 「編輯整段指令」 for the whole
 * command as text, several lines included. A command that is not a clean list of steps shows as
 * one whole chip. Only the field that changed is sent, so a time limit never brings back a step
 * just taken out.
 */
export function FolderCheck({
  team,
  folder,
  project,
  isOnly,
}: {
  team: Team;
  folder: string;
  project: TeamsProject | undefined;
  isOnly: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const set = useSetCheck(team);
  const queryClient = useQueryClient();
  const [editing, setEditing] = useState<Editing | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [wasWrapped, setWrapped] = useState(false);
  const command = project?.checkCommand ?? '';
  const minutes = project?.checkTimeoutMinutes ?? DEFAULT_TIMEOUT_MINUTES;
  const steps = stepsOf(command);
  const name = baseName(folder);

  const save = async (checkCommand: string): Promise<FlushResult> => {
    const bytes = byteLength(checkCommand);
    if (bytes > MAX_COMMAND_BYTES) {
      setProblem({ reason: 'tooLong', bytes });
      return 'invalid';
    }
    try {
      // An empty command removes the check.
      await set.mutateAsync({ folder, checkCommand });
      setProblem(null);
      return 'saved';
    } catch {
      return 'failed';
    }
  };

  /** The command the open editor would keep, or why it cannot. */
  const resultOf = (
    open: Editing,
  ):
    | { kind: 'ok'; command: string; wrapped: boolean }
    | { kind: 'refused'; reason: StepRefusal } => {
    if (open.kind === 'whole') {
      return { kind: 'ok', command: open.text.trim(), wrapped: false };
    }
    const list = steps ?? [];
    if (open.kind === 'step' && open.text.trim() === '') {
      return {
        kind: 'ok',
        command: joinSteps(list.filter((_, at) => at !== open.index)),
        wrapped: false,
      };
    }
    const prepared: PreparedStep = prepareStep(open.text);
    if (prepared.kind === 'refused') return prepared;
    const next =
      open.kind === 'add'
        ? [...list, prepared.step]
        : list.map((step, at) => (at === open.index ? prepared.step : step));
    return {
      kind: 'ok',
      command: joinSteps(next),
      wrapped: prepared.step !== open.text.trim(),
    };
  };

  const isChanged = (open: Editing | null): open is Editing => {
    if (!open) return false;
    if (open.kind === 'add') return open.text.trim() !== '';
    if (open.kind === 'whole') return open.text.trim() !== command;
    return open.text.trim() !== (steps?.[open.index] ?? '');
  };

  /** The folder's command as the team has it now, not as this render saw it. */
  const commandNow = () =>
    queryClient
      .getQueryData<TeamsProject[]>(queryKeys.teamsProjects(team.id))
      ?.find((one) => one.folder === folder)?.checkCommand ?? '';

  /**
   * A step or the whole check taken out can be put back for a moment. Untouched since, the
   * command comes back as it was; changed since, only the step taken out goes back among the
   * steps as they are now. Anything else stays as it is now, and the toast says so.
   */
  const remove = async (next: string, title: string, step?: { text: string; index: number }) => {
    const before = command;
    if ((await save(next)) !== 'saved') return;
    showToast({
      title,
      action: {
        label: t('teamsSettings.file.undo'),
        onAction: () => {
          const now = commandNow();
          if (now === next) {
            set.mutate({ folder, checkCommand: before });
            return;
          }
          const current = stepsOf(now);
          if (step && current && !current.includes(step.text)) {
            const back = current.toSpliced(Math.min(step.index, current.length), 0, step.text);
            set.mutate({ folder, checkCommand: joinSteps(back) });
            return;
          }
          showToast({ title: t('teamsSettings.file.checks.undoChanged') });
        },
      },
    });
  };

  const commit = async (open: Editing | null = editing): Promise<FlushResult> => {
    if (!isChanged(open)) {
      setEditing(null);
      setProblem(null);
      return 'saved';
    }
    const result = resultOf(open);
    if (result.kind === 'refused') {
      setProblem({ reason: result.reason });
      return 'invalid';
    }
    const outcome = await save(result.command);
    if (outcome === 'saved') {
      setEditing(null);
      setWrapped(result.wrapped);
    }
    return outcome;
  };

  usePendingEdit(isChanged(editing), () => commit());

  const open = (next: Editing) => {
    setProblem(null);
    setWrapped(false);
    setEditing(next);
  };
  const cancel = () => {
    setEditing(null);
    setProblem(null);
  };
  const isBusy = set.isPending || editing !== null;
  const stepKeys = (event: { key: string; preventDefault: () => void }) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      void commit();
    } else if (event.key === 'Escape') {
      // Ends this edit only; the sheet stays open.
      event.preventDefault();
      cancel();
    }
  };

  const stepField = (text: string, label: string, onChange: (text: string) => void) => (
    <TextField
      aria-label={label}
      value={text}
      onChange={onChange}
      isInvalid={problem !== null || undefined}
      className={styles.cmdField}
      autoFocus
      onKeyDown={stepKeys}
    >
      <Input
        className={styles.cmdInput}
        placeholder={t('teamsSettings.file.checks.placeholder')}
        size={Math.max(12, text.length + 2)}
        {...PLAIN_TYPING}
      />
    </TextField>
  );

  const chips = (
    <span className={styles.chips}>
      {editing?.kind === 'whole' ? (
        <span className={styles.editingNote}>{t('teamsSettings.file.checks.editingWhole')}</span>
      ) : steps === null ? (
        <span className={styles.cmd} data-whole="">
          <Button
            className={styles.cmdText}
            isDisabled={isBusy}
            aria-label={t('teamsSettings.file.checks.editWhole', { folder: name })}
            onPress={() => open({ kind: 'whole', text: command })}
          >
            {command}
          </Button>
          <Button
            className={styles.cmdRemove}
            isDisabled={isBusy}
            aria-label={t('teamsSettings.file.checks.removeWhole', { folder: name })}
            onPress={() =>
              void remove('', t('teamsSettings.file.checks.removedWhole', { folder: name }))
            }
          >
            <X aria-hidden="true" />
          </Button>
        </span>
      ) : (
        steps.map((step, index) =>
          editing?.kind === 'step' && editing.index === index ? (
            // biome-ignore lint/suspicious/noArrayIndexKey: the step being edited is a place.
            <span key={`edit-${index}`}>
              {stepField(
                editing.text,
                t('teamsSettings.file.checks.editLabel', { command: step }),
                (text) => setEditing({ kind: 'step', index, text }),
              )}
            </span>
          ) : (
            // biome-ignore lint/suspicious/noArrayIndexKey: the same step may come twice.
            <span key={`${index}-${step}`} className={styles.cmd}>
              <Button
                className={styles.cmdText}
                isDisabled={isBusy}
                aria-label={t('teamsSettings.file.checks.edit', { command: step })}
                onPress={() => open({ kind: 'step', index, text: step })}
              >
                {step}
              </Button>
              <Button
                className={styles.cmdRemove}
                isDisabled={isBusy}
                aria-label={t('teamsSettings.file.checks.remove', { command: step })}
                onPress={() =>
                  void remove(
                    joinSteps(steps.filter((_, at) => at !== index)),
                    t('teamsSettings.file.checks.removedStep', { command: step }),
                    { text: step, index },
                  )
                }
              >
                <X aria-hidden="true" />
              </Button>
            </span>
          ),
        )
      )}
      {steps !== null &&
        (editing?.kind === 'add' ? (
          stepField(
            editing.text,
            t('teamsSettings.file.checks.newLabel', { folder: name }),
            (text) => setEditing({ kind: 'add', text }),
          )
        ) : (
          <Button
            className={styles.addCmd}
            isDisabled={isBusy}
            aria-label={t('teamsSettings.file.checks.add', { folder: name })}
            onPress={() => open({ kind: 'add', text: '' })}
          >
            <Plus aria-hidden="true" />
          </Button>
        ))}
    </span>
  );

  const hasCommand = command.trim() !== '';
  const key = hasCommand
    ? isOnly
      ? 'teamsSettings.file.checks.run'
      : 'teamsSettings.file.checks.runIn'
    : isOnly
      ? 'teamsSettings.file.checks.none'
      : 'teamsSettings.file.checks.noneIn';

  return (
    <div className={styles.check}>
      <p className={styles.sentence}>
        <Trans
          i18nKey={key}
          values={escapedValues({ folder: name })}
          shouldUnescape
          components={{ b: <b />, cmds: <Slot content={chips} /> }}
        />
        {hasCommand && (
          <>
            {' '}
            <Trans
              i18nKey="teamsSettings.file.checks.timeout"
              components={{
                pick: (
                  <SentencePick
                    label={t('teamsSettings.file.checks.timeoutLabel', { folder: name })}
                    value={minutes}
                    options={timeoutChoices(minutes).map((value) => ({
                      id: value,
                      label: format.duration(value * MINUTE),
                    }))}
                    onChange={(value) => set.mutate({ folder, checkTimeoutMinutes: value })}
                  />
                ),
              }}
            />
          </>
        )}
      </p>
      {editing?.kind === 'whole' ? (
        <div className={styles.wholeEditor}>
          <TextField
            aria-label={t('teamsSettings.file.checks.wholeLabel', { folder: name })}
            value={editing.text}
            onChange={(text) => setEditing({ kind: 'whole', text })}
            isInvalid={problem !== null || undefined}
            className={styles.wholeField}
          >
            <TextArea
              className={styles.wholeArea}
              rows={Math.min(8, Math.max(3, editing.text.split('\n').length + 1))}
              autoFocus
              {...PLAIN_TYPING}
              onKeyDown={(event) => {
                if (event.key === 'Escape') {
                  // Ends this edit only; the sheet stays open.
                  event.preventDefault();
                  event.stopPropagation();
                  cancel();
                } else if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
                  event.preventDefault();
                  void commit();
                }
              }}
            />
          </TextField>
          <div className={styles.wholeActions}>
            <span className={styles.wholeHint}>{t('teamsSettings.file.checks.wholeHint')}</span>
            <Button className={styles.smallButton} onPress={cancel}>
              {t('common.cancel')}
            </Button>
            <Button
              className={styles.primarySmall}
              isDisabled={set.isPending}
              onPress={() => void commit()}
            >
              {t('common.save')}
            </Button>
          </div>
        </div>
      ) : (
        editing === null && (
          <Button
            className={styles.textButton}
            data-whole-edit=""
            isDisabled={set.isPending}
            onPress={() => open({ kind: 'whole', text: command })}
          >
            <Pencil aria-hidden="true" />
            {t('teamsSettings.file.checks.editWholeButton')}
          </Button>
        )
      )}
      {problem && (
        <p className={styles.danger} role="alert">
          {problem.reason === 'tooLong'
            ? t('teamsSettings.projects.checkTooLong', {
                max: MAX_COMMAND_BYTES,
                count: problem.bytes,
              })
            : t(`teamsSettings.file.checks.refused.${problem.reason}`)}
        </p>
      )}
      {wasWrapped && <p className={styles.quietNote}>{t('teamsSettings.file.checks.wrapped')}</p>}
      {set.error && (
        <div role="alert" className={styles.notice}>
          <ErrorNotice
            error={toApiError(set.error)}
            title={t('teamsSettings.projects.checkRefused', { name })}
          />
        </div>
      )}
    </div>
  );
}
