// What the person does on a card of the tray or on one of 監工's questions: it says how it went,
// and the card goes at once rather than when the next inbox comes.
import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewInbox } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { putGoal, putTask } from '../../crewMutations';
import { draftKeyOf } from '../../model/inbox';
import { useRefusal } from '../../useRefusal';
import { forgetReply, setSending } from './useReplies';

function removeCard(client: QueryClient, project: string, card: string): void {
  client.setQueryData<CrewInbox>(queryKeys.crewInbox(project), (inbox) =>
    inbox ? { ...inbox, items: inbox.items.filter((item) => draftKeyOf(item) !== card) } : inbox,
  );
}

/** One card's actions, one at a time; `running` names the one under way. */
export function useAnswers(project: string, card: string) {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const [running, setRunning] = useState<string | null>(null);
  const busy = useRef(false);

  async function run(action: string, said: string, call: () => Promise<void>): Promise<void> {
    if (busy.current) return;
    busy.current = true;
    setRunning(action);
    // The card may go as the daemon's events come, before the answer does.
    setSending(card, true);
    try {
      await call();
      removeCard(queryClient, project, card);
      forgetReply(card);
      announce(said);
    } catch (error) {
      if (toApiError(error).params?.reason === 'not_a_command') {
        showToast({ title: t('crewRail.tray.notCommand'), tone: 'warn' });
      } else refuse(error);
      // Dealt with elsewhere in the meantime: read what still waits.
      void queryClient.invalidateQueries({ queryKey: queryKeys.crewInbox(project) });
    } finally {
      busy.current = false;
      setSending(card, false);
      setRunning(null);
    }
  }

  return {
    running,
    /** A member's question. */
    answer: (task: string, question: string, answer: string, action = answer) =>
      run(action, t('crewRail.tray.said.answered'), async () => {
        putTask(queryClient, await client.call('crew.answer', { task, question, answer }));
      }),
    /** A member's command waiting for approval. */
    decide: (task: string, question: string, approve: boolean, note?: string) =>
      run(
        approve ? 'approve' : 'deny',
        t(approve ? 'crewRail.tray.said.approved' : 'crewRail.tray.said.denied'),
        async () => {
          const params = { task, question, approve, ...(note ? { note } : {}) };
          putTask(queryClient, await client.call('crew.approve', params));
        },
      ),
    /** One of 監工's questions, or a reply to what it told the person. */
    answerAsk: (goal: string, ask: string, answer: string, action = answer) =>
      run(action, t('crewRail.tray.said.answered'), async () => {
        putGoal(queryClient, await client.call('crew.answerAsk', { goal, ask, answer }));
      }),
    dismissAsk: (goal: string, ask: string) =>
      run('dismiss', t('crewRail.tray.said.dismissed'), async () => {
        putGoal(queryClient, await client.call('crew.dismissAsk', { goal, ask }));
      }),
    /** The goal's work into the person's branch, which they agreed to be asked about. */
    land: (goal: string) =>
      run('land', t('crewRail.tray.said.landing'), async () => {
        const landed = await client.call('crew.landGoal', { goal });
        putGoal(queryClient, landed);
        if (landed.landing?.state === 'blocked') {
          const problem = landed.landing.problem ?? 'git';
          showToast({ title: t(`crew.goals.landing.${problem}`), tone: 'warn' });
        }
      }),
  };
}

export type Answers = ReturnType<typeof useAnswers>;
