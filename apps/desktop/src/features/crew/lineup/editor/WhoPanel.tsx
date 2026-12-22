import { Check, ChevronLeft, Plus } from 'lucide-react';
import { useState } from 'react';
import { Button, Header, ListBox, ListBoxItem, ListBoxSection, Text } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHostAgents } from '@/ipc/queries';
import type { CrewMember, CrewWorker, HostAgent } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { placeWord, workerWords } from '../../model/words';
import { isAccount, workerKey, workerOf } from '../../model/workers';
import { type FaceDot, WorkerFace } from '../../people/WorkerFace';
import { AgentSheet } from '../../project/agents/AgentSheet';
import { useWhen } from '../../useWhen';
import { useWorkers } from '../../useWorkers';
import type { MemberPatch } from '../edits/memberPatch';
import type { CrewEdits } from '../edits/useCrewEdits';
import { meterSentence, runOutShort } from '../quota/barWords';
import { QuotaTrack } from '../quota/QuotaTrack';
import { barsOf, cardBars, runsOutSoon } from '../quota/quotaBars';
import styles from './WhoPanel.module.css';

export const faceDot = (worker: CrewWorker): FaceDot => worker.state;

/**
 * One to choose: who, how it stands, and its fullest window, with a stale reading's age by it or
 * about when it runs out at this rate.
 */
function WorkerRow({ worker, now }: { worker: CrewWorker; now: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { clock } = useWhen();
  const words = workerWords(t, worker, now, clock);
  const [bar] = cardBars(barsOf(worker, now));
  const relative = (at: number) => format.relative(at, now);
  const runOut = bar ? runOutShort(t, bar, now) : '';
  return (
    <ListBoxItem
      id={workerKey(worker.worker)}
      textValue={worker.name}
      aria-label={`${worker.name}${t('crewLineup.join')}${words.text}`}
      className={styles.item}
    >
      {({ isSelected }) => (
        <>
          <WorkerFace worker={worker.worker} name={worker.name} size={26} dot={faceDot(worker)} />
          <span className={styles.text}>
            <span className={styles.name}>{worker.name}</span>
            <span className={styles.state} data-tone={words.tone}>
              {words.text}
            </span>
          </span>
          {bar && (
            <span className={styles.usage} aria-hidden="true">
              {bar.isStale && <span className={styles.age}>{relative(bar.observedAt)}</span>}
              {runOut && (
                <span className={styles.runOut} data-soon={runsOutSoon(bar, now) || undefined}>
                  {runOut}
                </span>
              )}
              <QuotaTrack bar={bar} className={styles.gauge} />
            </span>
          )}
          {bar && (
            <Text slot="description" className="visually-hidden">
              {meterSentence(t, bar, now, format.locale, relative)}
            </Text>
          )}
          <span className={styles.check}>{isSelected && <Check aria-hidden="true" />}</span>
        </>
      )}
    </ListBoxItem>
  );
}

/** Which program it is: two agents of the same one take the same models. */
function programOf(worker: CrewWorker, agents: readonly HostAgent[]): string {
  const { worker: reference, kind } = worker;
  const cli =
    'agent' in reference ? agents.find((agent) => agent.id === reference.agent)?.cli : undefined;
  return cli ? `${kind}:${cli.id}` : kind;
}

/** What a card becomes when someone else does it: choices that were the other's own go. */
export function patchForWorker(
  member: CrewMember,
  from: CrewWorker | null | undefined,
  to: CrewWorker,
  agents: readonly HostAgent[],
): MemberPatch {
  const keeps = from ? programOf(from, agents) === programOf(to, agents) : false;
  return {
    worker: to.worker,
    workerName: to.name,
    ...(keeps ? {} : { model: undefined, effort: undefined, tier: undefined }),
    ...(member.isLead && !isAccount(to.worker) ? { isLead: undefined } : {}),
    ...(member.engine && !isAccount(to.worker) ? { engine: undefined } : {}),
  };
}

/** Who does it: the accounts, then the agents on this computer, each as it is now. */
export function WhoPanel({
  member,
  edits,
  onBack,
}: {
  member: CrewMember;
  edits: CrewEdits;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const now = useNow(30_000);
  const { workers } = useWorkers();
  const { data: hostAgents } = useHostAgents();
  const [isAdding, setAdding] = useState(false);
  const accounts = (workers ?? []).filter((worker) => isAccount(worker.worker));
  // Only an account leads, so a lead has no agents to choose from.
  const agents = member.isLead ? [] : (workers ?? []).filter((worker) => !isAccount(worker.worker));
  const current = workerKey(member.worker);
  const pick = (key: string) => {
    const found = workers?.find((worker) => workerKey(worker.worker) === key);
    if (!found) return;
    if (key !== current) {
      const from = workerOf(workers, member.worker);
      edits.patch(member.id, patchForWorker(member, from, found, hostAgents ?? []));
    }
    onBack();
  };
  return (
    <div className={styles.panel}>
      <header className={styles.head}>
        <Button className={styles.back} aria-label={t('crewLineup.editor.back')} onPress={onBack}>
          <ChevronLeft aria-hidden="true" />
        </Button>
        <span className={styles.title}>{t('crewLineup.editor.who')}</span>
        {!member.isLead && (
          <Button
            className={styles.back}
            aria-label={t('crewLineup.editor.newAgent')}
            onPress={() => setAdding(true)}
          >
            <Plus aria-hidden="true" />
          </Button>
        )}
      </header>
      <ListBox
        aria-label={t('crewLineup.editor.who')}
        className={styles.list}
        autoFocus
        selectionMode="single"
        escapeKeyBehavior="none"
        selectedKeys={[current]}
        // Nothing left is the chosen one picked again, which stays.
        onSelectionChange={(keys) => {
          if (keys !== 'all') pick([...keys].map(String)[0] ?? current);
        }}
      >
        <ListBoxSection>
          <Header className={styles.header}>{t('crewLineup.editor.accounts')}</Header>
          {accounts.map((worker) => (
            <WorkerRow key={workerKey(worker.worker)} worker={worker} now={now} />
          ))}
        </ListBoxSection>
        {agents.length > 0 && (
          <ListBoxSection>
            <Header className={styles.header}>{placeWord(t)}</Header>
            {agents.map((worker) => (
              <WorkerRow key={workerKey(worker.worker)} worker={worker} now={now} />
            ))}
          </ListBoxSection>
        )}
      </ListBox>
      {isAdding && <AgentSheet isOpen onOpenChange={setAdding} />}
    </div>
  );
}
