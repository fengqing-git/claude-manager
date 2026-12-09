import { useQueryClient } from '@tanstack/react-query';
import { Check } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { TextArea, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useCrewHandbook } from '@/ipc/crewQueries';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { useTyping } from '../lineup/editor/useTyping';
import { MAX_HANDBOOK_BYTES } from '../lineup/model/limits';
import { handbookSize, kibibytes, lineRange, refusedLine, secretLines } from './handbookModel';
import styles from './ProjectSheet.module.css';
import { Section } from './Section';

const REST_MS = 900;

/**
 * What 駕駛員 reads each time it takes a goal up, kept as it is typed. A line that looks like a
 * secret is named and never kept; what 駕駛員 wrote meanwhile is offered, not written over.
 */
export function HandbookSection({ project }: { project: string }) {
  const { t } = useTranslation();
  const format = useFormat();
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const { data: saved, isPending, error, isError } = useCrewHandbook(project);
  const area = useRef<HTMLTextAreaElement>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [state, setState] = useState<'idle' | 'saving' | 'saved'>('idle');
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  /** The words the draft started from, or that were kept last. */
  const base = useRef<string | null>(null);
  const timer = useRef<number | null>(null);
  const text = draft ?? saved?.text ?? '';
  const size = handbookSize(text);
  const [secret] = secretLines(text, 1);
  const theirs =
    draft !== null && saved && base.current !== null && saved.text !== base.current
      ? saved.text
      : null;
  const canKeep = !size.isTooLarge && secret === undefined && theirs === null;

  const latest = useRef({ draft, canKeep });
  latest.current = { draft, canKeep };
  const save = useRef(async () => {});
  save.current = async () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    const { draft: words, canKeep: may } = latest.current;
    if (words === null || !may || words === base.current) return;
    const before = base.current;
    base.current = words;
    setState('saving');
    setRefusal(null);
    try {
      const kept = await daemon.call('crew.setHandbook', { project, text: words });
      queryClient.setQueryData(queryKeys.crewHandbook(project), kept);
      setState('saved');
    } catch (failure) {
      base.current = before;
      setState('idle');
      setRefusal(toApiError(failure));
    }
  };
  useEffect(() => () => void save.current(), []);

  /** What stood there before 駕駛員 changed it. */
  const restore = async (words: string) => {
    setRefusal(null);
    try {
      const kept = await daemon.call('crew.setHandbook', { project, text: words });
      queryClient.setQueryData(queryKeys.crewHandbook(project), kept);
      setState('saved');
    } catch (failure) {
      setRefusal(toApiError(failure));
    }
  };

  const rest = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void save.current(), REST_MS);
  };
  const { typed, composition } = useTyping(rest);
  const edit = (next: string) => {
    if (draft === null) base.current = saved?.text ?? '';
    setDraft(next);
    setState('idle');
    setRefusal(null);
    typed(next);
  };
  const refused = refusal ? refusedLine(refusal) : null;
  const line = refused ?? secret ?? null;
  const showLine = () => {
    if (line === null || !area.current) return;
    const [start, end] = lineRange(text, line);
    area.current.focus();
    area.current.setSelectionRange(start, end);
  };
  return (
    <Section
      title={t('crewLineup.project.handbook')}
      about={t('crewLineup.project.handbookAbout')}
      action={
        <span className={styles.size} data-over={size.isTooLarge || undefined}>
          {state === 'saved' && (
            <Check className={styles.saved} role="img" aria-label={t('crewLineup.project.saved')} />
          )}
          {size.bytes > 0 &&
            `${kibibytes(size.bytes, format.locale)} / ${kibibytes(MAX_HANDBOOK_BYTES, format.locale)}`}
        </span>
      }
    >
      {isError && !saved && (
        <ErrorNotice error={toApiError(error)} title={t('crewLineup.project.handbookUnread')} />
      )}
      {theirs === null && draft === null && saved?.by === 'lead' && saved.before !== undefined && (
        <div className={styles.notice}>
          <span>{t('crewLineup.project.handbookByLead')}</span>
          <Button size="small" onPress={() => void restore(saved.before ?? '')}>
            {t('crewLineup.project.handbookBack')}
          </Button>
        </div>
      )}
      {theirs !== null && (
        <div className={styles.notice} role="alert">
          <span>{t('crewLineup.project.handbookChanged')}</span>
          <Button
            size="small"
            onPress={() => {
              setDraft(null);
              setState('idle');
            }}
          >
            {t('crewLineup.project.takeTheirs')}
          </Button>
          <Button
            size="small"
            onPress={() => {
              base.current = saved?.text ?? null;
              latest.current = { draft, canKeep: !size.isTooLarge && secret === undefined };
              void save.current();
            }}
          >
            {t('crewLineup.project.keepMine')}
          </Button>
        </div>
      )}
      <TextField
        aria-label={t('crewLineup.project.handbook')}
        value={text}
        onChange={edit}
        isDisabled={isPending}
        isInvalid={size.isTooLarge || line !== null}
        onBlur={() => void save.current()}
      >
        <TextArea
          ref={area}
          rows={5}
          className={styles.handbook}
          placeholder={t('crewLineup.project.handbookPlaceholder')}
          spellCheck={false}
          {...composition}
        />
      </TextField>
      {line !== null && (
        <p className={styles.problem} role="alert">
          {t('crewLineup.project.secretLine', { line })}
          <Button variant="plain" size="small" onPress={showLine}>
            {t('crewLineup.project.showLine')}
          </Button>
        </p>
      )}
      {refusal && refused === null && (
        <div role="alert">
          <ErrorNotice error={refusal} title={t('crewLineup.project.handbookRefused')} />
        </div>
      )}
    </Section>
  );
}
