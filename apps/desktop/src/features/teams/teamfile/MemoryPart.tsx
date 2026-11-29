import { useQueryClient } from '@tanstack/react-query';
import { ShieldAlert, TriangleAlert } from 'lucide-react';
import { Fragment, useEffect, useRef, useState } from 'react';
import { Button, TextArea, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import { useTeamMemory } from '@/ipc/teamsQueries';
import type { ApiError, Team, TeamMemory } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { MAX_TEAM_MEMORY_BYTES } from '../settings/limits';
import {
  kibibytes,
  lineRange,
  memorySize,
  refusedLine,
  secretLines,
} from '../settings/memory/memoryModel';
import { type FlushResult, usePendingEdit } from './pendingEdits';
import { Section } from './Section';
import styles from './TeamFile.module.css';

type Problem =
  | { kind: 'conflict'; latest: TeamMemory }
  | { kind: 'secret'; line: number }
  | { kind: 'refused'; error: ApiError };

/** `code` in a line, set in monospace; the rest as plain text, never as markup. */
function withCode(text: string) {
  return text.split(/`([^`]+)`/).map((piece, index) =>
    index % 2 === 1 ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one line, in order.
      <code key={index} className={styles.mono}>
        {piece}
      </code>
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one line, in order.
      <Fragment key={index}>{piece}</Fragment>
    ),
  );
}

/** The memory as a page to read: headings, points and code set apart, nothing else read as markup. */
function MemoryDocument({ text }: { text: string }) {
  const lines = text.split('\n');
  return (
    <div className={styles.document}>
      {lines.map((line, index) => {
        const key = `${index}-${line.length}`;
        if (line.trim() === '') return <span key={key} className={styles.gap} />;
        const heading = line.match(/^#{1,6}\s+(.*)$/);
        if (heading) {
          return (
            <span key={key} className={styles.docHeading}>
              {withCode(heading[1] ?? '')}
            </span>
          );
        }
        const point = line.match(/^\s*[-*]\s+(.*)$/);
        return (
          <span key={key} className={point ? styles.docPoint : styles.docLine}>
            {withCode(point ? (point[1] ?? '') : line)}
          </span>
        );
      })}
    </div>
  );
}

/**
 * 團隊記憶: what every member takes along when it takes a task. Read as a page; 編輯 opens it
 * for words. 監工 keeps it too, so an edit that crosses one of its says so and keeps the
 * person's words; a line that looks like a key or password is named and never kept.
 */
export function MemoryPart({ team }: { team: Team }) {
  const { t } = useTranslation();
  const format = useFormat();
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const memory = useTeamMemory(team.id);
  const area = useRef<HTMLTextAreaElement>(null);
  const [draft, setDraft] = useState<string | null>(null);
  /** The revision the draft was started from. */
  const [base, setBase] = useState<number | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [isSaving, setSaving] = useState(false);
  /** The words a save sent, while it is on its way; what the person types meanwhile stays. */
  const sent = useRef<string | null>(null);
  const typed = useRef<string | null>(null);
  typed.current = draft;
  const saved = memory.data;
  const isEditing = draft !== null;
  const text = draft ?? saved?.text ?? '';
  const isChanged = isEditing && draft !== (saved?.text ?? '');
  const size = memorySize(text);
  const flagged = isEditing ? secretLines(text) : [];

  // 監工 wrote while the person was editing: said at once, not only when saving.
  // The person's own save coming back as an event before its answer is not 監工's write.
  useEffect(() => {
    if (!saved || base === null || draft === null || isSaving) return;
    if (sent.current !== null && saved.text === sent.current) return;
    if (saved.revision !== base && saved.text !== draft) {
      setProblem({ kind: 'conflict', latest: saved });
    }
  }, [saved, base, draft, isSaving]);

  const startEditing = () => {
    setDraft(saved?.text ?? '');
    setBase(saved?.revision ?? 0);
    setProblem(null);
    window.setTimeout(() => area.current?.focus(), 0);
  };

  const edit = (next: string) => {
    setDraft(next);
    if (problem?.kind === 'secret' || problem?.kind === 'refused') setProblem(null);
  };

  const showLine = (line: number) => {
    const element = area.current;
    if (!element) return;
    const [start, end] = lineRange(text, line);
    element.focus();
    element.setSelectionRange(start, end);
  };

  const stop = () => {
    setDraft(null);
    setBase(null);
    setProblem(null);
  };

  const save = async (revision = base ?? saved?.revision ?? 0): Promise<FlushResult> => {
    if (size.isTooLarge) return 'invalid';
    if (isSaving) return 'failed';
    if (!isChanged) {
      stop();
      return 'saved';
    }
    setSaving(true);
    setProblem(null);
    sent.current = text;
    try {
      const next = await daemon.call('teams.setMemory', { team: team.id, text, revision });
      queryClient.setQueryData(queryKeys.teamMemory(team.id), next);
      if (typed.current === null || typed.current === text) stop();
      // Typed on while it saved: those words stay, an edit of what was just kept.
      else setBase(next.revision);
      return 'saved';
    } catch (failure) {
      const error = toApiError(failure);
      const line = refusedLine(error);
      if (line !== null) {
        setProblem({ kind: 'secret', line });
        showLine(line);
      } else if (error.code === 'conflict') {
        const latest = await daemon.call('teams.memory', { team: team.id }).catch(() => null);
        if (latest) {
          queryClient.setQueryData(queryKeys.teamMemory(team.id), latest);
          setProblem({ kind: 'conflict', latest });
        } else {
          setProblem({ kind: 'refused', error });
        }
      } else {
        setProblem({ kind: 'refused', error });
      }
      return line !== null ? 'invalid' : 'failed';
    } finally {
      sent.current = null;
      setSaving(false);
    }
  };

  // Closing the sheet keeps the words being typed, unless a line would be refused as a secret.
  usePendingEdit(isChanged, async () => (flagged.length > 0 ? 'invalid' : save()));

  const who = saved?.updatedBy ? t(`teamsSettings.memory.by.${saved.updatedBy}`) : null;
  const aside = isEditing ? (
    <>
      <span className={styles.asideText} data-over={size.isTooLarge || undefined}>
        <span aria-hidden="true">
          {kibibytes(size.bytes, format.locale)} / {kibibytes(MAX_TEAM_MEMORY_BYTES, format.locale)}
        </span>
        <span className="visually-hidden">
          {t('teamsSettings.memory.sizeSpoken', {
            used: kibibytes(size.bytes, format.locale),
            max: kibibytes(MAX_TEAM_MEMORY_BYTES, format.locale),
          })}
        </span>
      </span>
      <Button className={styles.smallButton} isDisabled={isSaving} onPress={stop}>
        {t('common.cancel')}
      </Button>
      <Button
        className={styles.primarySmall}
        isDisabled={size.isTooLarge || isSaving}
        onPress={() => void save()}
      >
        {t('common.save')}
      </Button>
    </>
  ) : (
    <>
      {saved?.updatedAt && who && (
        <span className={styles.asideText}>
          {t('teamsSettings.file.memory.updated', { who, time: format.clock(saved.updatedAt) })}
        </span>
      )}
      {saved && (
        <Button className={styles.smallButton} onPress={startEditing}>
          {t('teamsSettings.file.memory.edit')}
        </Button>
      )}
    </>
  );

  return (
    <Section id="memory" title={t('teamsSettings.file.sections.memory')} aside={aside}>
      {memory.isPending ? (
        <div className={styles.well} role="status" aria-label={t('common.loading')}>
          <div className={styles.skeleton} aria-hidden="true">
            {[34, 82, 68, 74].map((width) => (
              <span key={width} className={styles.skelLine} style={{ width: `${width}%` }} />
            ))}
          </div>
        </div>
      ) : memory.isError && !saved ? (
        <ErrorNotice
          error={toApiError(memory.error)}
          title={t('teamsSettings.memory.loadFailed')}
        />
      ) : isEditing ? (
        <div className={styles.memoryEdit}>
          <p className={styles.warning}>
            <ShieldAlert aria-hidden="true" />
            <span>{t('teamsSettings.memory.secrets')}</span>
          </p>
          {problem?.kind === 'conflict' && (
            <div className={styles.conflict} role="alert">
              <TriangleAlert aria-hidden="true" />
              <div className={styles.conflictText}>
                <strong>
                  {t('teamsSettings.memory.conflict', {
                    who: t(`teamsSettings.memory.by.${problem.latest.updatedBy ?? 'lead'}`),
                  })}
                </strong>
                <span>{t('teamsSettings.memory.conflictBody')}</span>
              </div>
              <div className={styles.conflictActions}>
                <Button className={styles.smallButton} onPress={stop}>
                  {t('teamsSettings.memory.takeLatest')}
                </Button>
                <Button
                  className={styles.primarySmall}
                  isDisabled={isSaving}
                  onPress={() => {
                    setBase(problem.latest.revision);
                    void save(problem.latest.revision);
                  }}
                >
                  {t('teamsSettings.memory.keepMine')}
                </Button>
              </div>
            </div>
          )}
          <TextField
            aria-label={t('teamsSettings.file.sections.memory')}
            value={text}
            onChange={edit}
            isInvalid={size.isTooLarge || problem?.kind === 'secret' || undefined}
            className={styles.memoryField}
          >
            <TextArea
              ref={area}
              className={styles.memoryArea}
              placeholder={t('teamsSettings.memory.placeholder')}
              spellCheck={false}
              autoCorrect="off"
              autoCapitalize="off"
              onKeyDown={(event) => {
                if (event.key === 'Escape') {
                  // Ends the typing, not the sheet: the words stay, kept when it closes. The focus
                  // moves to the section's heading, so the next Escape reaches the sheet.
                  event.preventDefault();
                  event.stopPropagation();
                  document.getElementById('team-file-memory')?.focus();
                  return;
                }
                if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 's') {
                  event.preventDefault();
                  void save();
                }
              }}
            />
          </TextField>
          {problem?.kind === 'secret' ? (
            <p className={styles.danger} role="alert">
              {t('teamsSettings.memory.secretRefused', { line: problem.line })}
            </p>
          ) : flagged.length > 0 ? (
            <p className={styles.warn}>
              {t('teamsSettings.memory.secretLines', {
                lines: format.list(flagged.map(String)),
                count: flagged.length,
              })}
              <Button className={styles.textButton} onPress={() => showLine(flagged[0] ?? 1)}>
                {t('teamsSettings.memory.showLine')}
              </Button>
            </p>
          ) : null}
          {problem?.kind === 'refused' && (
            <div role="alert">
              <ErrorNotice error={problem.error} title={t('teamsSettings.memory.refused')} />
            </div>
          )}
        </div>
      ) : (
        <div className={styles.well}>
          {saved?.text ? (
            <MemoryDocument text={saved.text} />
          ) : (
            <p className={styles.emptyMemory}>{t('teamsSettings.file.memory.empty')}</p>
          )}
          <span className={styles.wellNote}>{t('teamsSettings.file.memory.note')}</span>
        </div>
      )}
    </Section>
  );
}
