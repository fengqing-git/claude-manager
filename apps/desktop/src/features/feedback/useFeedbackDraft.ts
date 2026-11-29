import { useCallback, useEffect, useRef, useState } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, FeedbackDraft, FeedbackImage } from '@/ipc/types';
import { encodeImage } from './images';
import { useDiagnosticsSummary } from './useDiagnosticsSummary';

export type DraftState =
  | { status: 'preparing' }
  | { status: 'ready'; draft: FeedbackDraft }
  | { status: 'failed'; error: ApiError };

/** A screenshot on its way in, in, or refused. */
export type Screenshot =
  | { key: string; name: string; status: 'adding' }
  | { key: string; name: string; status: 'added'; image: FeedbackImage }
  | { key: string; name: string; status: 'failed'; error: ApiError };

/** What a screenshot is read from: a file the web view holds, or a path the shell dropped. */
export type ScreenshotSource = { name: string; blob: Blob } | { name: string; path: string };

/**
 * The report's draft: gathered when the form opens, forgotten (with what it gathered) when
 * the form goes away unless it was sent. Screenshots are added to it one by one.
 */
export function useFeedbackDraft() {
  const client = useDaemon();
  const summary = useDiagnosticsSummary({ withChecks: false });
  const [state, setState] = useState<DraftState>({ status: 'preparing' });
  const [screenshots, setScreenshots] = useState<Screenshot[]>([]);
  const draftId = useRef<string | null>(null);
  const isSent = useRef(false);
  const summaryRef = useRef(summary);
  summaryRef.current = summary;

  // Each preparation counts; an answer for an older one (or after closing) is discarded.
  const generation = useRef(0);
  /** Screenshots added while the draft was still being gathered. */
  const waiting = useRef<{ key: string; source: ScreenshotSource }[]>([]);

  const upload = useCallback(
    async (draft: string, key: string, source: ScreenshotSource) => {
      try {
        const image = await client.call(
          'feedback.addImage',
          'blob' in source
            ? { draft, data: await encodeImage(source.blob) }
            : { draft, path: source.path },
        );
        setScreenshots((list) =>
          list.map((shot) =>
            shot.key === key ? { key, name: source.name, status: 'added', image } : shot,
          ),
        );
      } catch (error) {
        setScreenshots((list) =>
          list.map((shot) =>
            shot.key === key
              ? { key, name: source.name, status: 'failed', error: toApiError(error) }
              : shot,
          ),
        );
      }
    },
    [client],
  );

  const prepare = useCallback(async () => {
    generation.current += 1;
    const mine = generation.current;
    setState({ status: 'preparing' });
    try {
      const draft = await client.call('feedback.prepare', { summary: await summaryRef.current() });
      if (generation.current !== mine) {
        void client.call('feedback.discard', { draft: draft.id }).catch(() => {});
        return;
      }
      const previous = draftId.current;
      draftId.current = draft.id;
      if (previous) void client.call('feedback.discard', { draft: previous }).catch(() => {});
      setState({ status: 'ready', draft });
      for (const { key, source } of waiting.current.splice(0)) void upload(draft.id, key, source);
    } catch (error) {
      if (generation.current === mine) setState({ status: 'failed', error: toApiError(error) });
    }
  }, [client, upload]);

  /** Shows the picture at once; it is sent to the draft as soon as there is one. */
  const addScreenshot = useCallback(
    (source: ScreenshotSource) => {
      const key = crypto.randomUUID();
      setScreenshots((list) => [...list, { key, name: source.name, status: 'adding' }]);
      const draft = draftId.current;
      if (draft) void upload(draft, key, source);
      else waiting.current.push({ key, source });
    },
    [upload],
  );

  const removeScreenshot = useCallback(
    (key: string) => {
      setScreenshots((list) => {
        const shot = list.find((candidate) => candidate.key === key);
        const draft = draftId.current;
        if (shot?.status === 'added' && draft) {
          void client.call('feedback.removeImage', { draft, image: shot.image.id }).catch(() => {});
        }
        return list.filter((candidate) => candidate.key !== key);
      });
    },
    [client],
  );

  /** Forgets the draft and what it gathered, as closing the form does. */
  const discard = useCallback(() => {
    generation.current += 1;
    const id = draftId.current;
    draftId.current = null;
    if (id && !isSent.current) void client.call('feedback.discard', { draft: id }).catch(() => {});
  }, [client]);

  useEffect(() => {
    void prepare();
    return discard;
  }, [prepare, discard]);

  return {
    state,
    screenshots,
    draftId: state.status === 'ready' ? state.draft.id : null,
    retry: prepare,
    discard,
    addScreenshot,
    removeScreenshot,
    /** Once sent, the daemon has already forgotten the draft. */
    markSent: () => {
      isSent.current = true;
    },
  };
}
