import { useCallback, useState } from 'react';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, FeedbackPhase, FeedbackReceipt, SubmitFeedback } from '@/ipc/types';

export type SendState =
  | { status: 'editing' }
  | { status: 'sending'; phase: FeedbackPhase; sent: number; total: number }
  | { status: 'sent'; receipt: FeedbackReceipt }
  | { status: 'failed'; error: ApiError };

/** Sends a draft and follows its progress; sending the same draft again resumes it. */
export function useFeedbackSend(draft: string | null, onSent: () => void) {
  const client = useDaemon();
  const [state, setState] = useState<SendState>({ status: 'editing' });

  useDaemonEvents((event) => {
    if (event.event !== 'feedback.progress' || event.data.draft !== draft) return;
    const { phase, sentBytes, totalBytes } = event.data;
    setState((current) =>
      current.status === 'sending'
        ? { status: 'sending', phase, sent: sentBytes, total: totalBytes || current.total }
        : current,
    );
  });

  const send = useCallback(
    async (params: SubmitFeedback) => {
      setState({ status: 'sending', phase: 'packing', sent: 0, total: 0 });
      try {
        const receipt = await client.call('feedback.submit', params);
        onSent();
        setState({ status: 'sent', receipt });
      } catch (error) {
        const failure = toApiError(error);
        setState(
          failure.code === 'cancelled'
            ? { status: 'editing' }
            : { status: 'failed', error: failure },
        );
      }
    },
    [client, onSent],
  );

  return { state, send, edit: () => setState({ status: 'editing' }) };
}
