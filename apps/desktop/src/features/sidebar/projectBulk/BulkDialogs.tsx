import { ListVideo, ListX } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isCopyBlocked } from '@/features/accounts/copyRestriction';
import { usePlaceNames } from '@/features/claudeChat/history/InUseDialog';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { StartAccountDialog } from '../SidebarDialogs';
import styles from './BulkDialogs.module.css';
import { ASK_ABOVE } from './bulkRules';
import { joinSentences } from './bulkToasts';
import type { Unfinished } from './unfinished';
import type { CloseAsk, OpenAsk, ProjectBulk } from './useProjectBulk';

/** Conversations named in a dialog; past these the rest are counted. */
const MAX_ROWS = 4;

interface Row {
  key: string;
  title: string;
  note: string;
}

/** Which conversations it is about, each with what there is to know of it. */
function BulkList({ rows }: { rows: readonly Row[] }) {
  const { t } = useTranslation();
  const shown = rows.length > MAX_ROWS + 1 ? rows.slice(0, MAX_ROWS) : rows;
  const more = rows.length - shown.length;
  return (
    <ul className={styles.list}>
      {shown.map(({ key, title, note }) => (
        <li key={key} className={styles.row}>
          <span className={styles.title}>{title}</span>
          <span className={styles.note}>{note}</span>
        </li>
      ))}
      {more > 0 && <li className={styles.more}>{t('sidebar.bulk.more', { count: more })}</li>}
    </ul>
  );
}

/** What was last asked, so the words stay as they are while the dialog goes. */
function useLast<T>(value: T | null): T | null {
  const last = useRef(value);
  if (value !== null) last.current = value;
  return last.current;
}

export interface BulkDialogsProps {
  view: InstanceView;
  bulk: ProjectBulk;
  titleOf(key: string): string;
}

/** The questions before all of a folder's conversations open, or many tabs close. */
export function BulkDialogs({ view, bulk, titleOf }: BulkDialogsProps) {
  const { opening, answerOpen, closing, answerClose } = bulk;
  const isBlocked = isCopyBlocked(view.status) && opening?.facts.needsStart === true;
  return (
    <>
      {isBlocked && (
        <StartAccountDialog
          view={view}
          title=""
          isOpen
          onStart={() => answerOpen(null)}
          onCancel={() => answerOpen(null)}
        />
      )}
      <OpenDialog
        ask={isBlocked ? null : opening}
        account={view.instance.name}
        titleOf={titleOf}
        onAnswer={answerOpen}
      />
      <CloseDialog ask={closing} onAnswer={answerClose} />
    </>
  );
}

function OpenDialog({
  ask,
  account,
  titleOf,
  onAnswer,
}: {
  ask: OpenAsk | null;
  account: string;
  titleOf(key: string): string;
  onAnswer: ProjectBulk['answerOpen'];
}) {
  const { t } = useTranslation();
  const placeNames = usePlaceNames();
  const [takesOver, setTakesOver] = useState(false);
  useEffect(() => {
    if (ask) setTakesOver(false);
  }, [ask]);
  const last = useLast(ask);
  if (!last) return null;
  const { free, elsewhere } = last.plan;
  const { needsStart, isBesideDesktop } = last.facts;
  // With nothing else to open, opening them is taking them over.
  const isOnlyElsewhere = free.length === 0;
  const count = free.length + (takesOver || isOnlyElsewhere ? elsewhere.length : 0);
  const rows = elsewhere.map(({ node, session, places }) => ({
    key: session,
    title: titleOf(node.key),
    note: placeNames(places),
  }));
  const confirm = isOnlyElsewhere
    ? t('chat.history.inUse.takeOver')
    : t(`sidebar.bulk.ask.${needsStart ? 'confirmStart' : 'confirm'}`, { count });
  return (
    <AlertDialog
      isOpen={ask !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) onAnswer(null);
      }}
      tone="info"
      icon={<ListVideo />}
      hasFixedActions
      title={t(`sidebar.bulk.ask.${isOnlyElsewhere ? 'titleElsewhere' : 'title'}`, {
        count: isOnlyElsewhere ? elsewhere.length : free.length,
      })}
      actions={(close) => (
        <>
          {/* It may come seconds after the click, into what the person types by then. */}
          <Button autoFocus onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            onPress={() => onAnswer({ takesOver: takesOver || isOnlyElsewhere })}
          >
            {confirm}
          </Button>
        </>
      )}
    >
      {free.length + elsewhere.length > ASK_ABOVE && <p>{t('sidebar.bulk.ask.each')}</p>}
      {needsStart && <p>{t('sidebar.bulk.ask.start', { name: account })}</p>}
      {isBesideDesktop && <p>{t('startChoice.both.tab.body', { name: account })}</p>}
      {rows.length > 0 &&
        (isOnlyElsewhere ? (
          <p>{t('sidebar.bulk.ask.interleaved')}</p>
        ) : (
          <Checkbox
            isSelected={takesOver}
            onChange={setTakesOver}
            description={t('sidebar.bulk.ask.interleaved')}
          >
            {t('sidebar.bulk.ask.takeOver', { count: rows.length })}
          </Checkbox>
        ))}
      {rows.length > 0 && <BulkList rows={rows} />}
    </AlertDialog>
  );
}

function CloseDialog({
  ask,
  onAnswer,
}: {
  ask: CloseAsk | null;
  onAnswer: ProjectBulk['answerClose'];
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const last = useLast(ask);
  if (!last) return null;
  const { scope, total, stays, busy } = last;
  const idle = total - busy.length;
  const isOthers = scope.kind === 'others';
  const noteOf = ({ activity, tasks, queued, losesDraft, mayRun }: Unfinished) =>
    format.list([
      ...(activity ? [t(`sidebar.bulk.closing.kind.${activity}`)] : []),
      ...(tasks > 0 ? [t('sidebar.bulk.closing.kind.tasks', { count: tasks })] : []),
      ...(queued > 0 ? [t('sidebar.bulk.closing.kind.queued', { count: queued })] : []),
      ...(losesDraft ? [t('sidebar.bulk.closing.kind.draft')] : []),
      ...(mayRun ? [t('sidebar.bulk.closing.kind.shell')] : []),
    ]);
  const isCutOff = busy.some(({ unfinished }) => unfinished.activity || unfinished.tasks > 0);
  const losesDraft = busy.some(({ unfinished }) => unfinished.losesDraft);
  const losesQueued = busy.some(({ unfinished }) => unfinished.queued > 0);
  const isShellCut = busy.some(({ unfinished }) => unfinished.mayRun);
  return (
    <AlertDialog
      isOpen={ask !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) onAnswer(null);
      }}
      icon={<ListX />}
      hasFixedActions
      title={t(`sidebar.bulk.closing.${isOthers ? 'titleOthers' : 'title'}`, { count: total })}
      actions={(close) => (
        <div className={styles.stack}>
          {idle > 0 && (
            <Button variant="primary" className={styles.wide} onPress={() => onAnswer('idle')}>
              {t('sidebar.bulk.closing.idleOnly', { count: idle })}
            </Button>
          )}
          <Button tone="danger" className={styles.wide} onPress={() => onAnswer('all')}>
            {t('sidebar.bulk.closing.all', { count: total })}
          </Button>
          <Button autoFocus className={styles.wide} onPress={close}>
            {t('common.cancel')}
          </Button>
        </div>
      )}
    >
      <p>{t(`sidebar.bulk.closing.${isOthers ? 'busyOthers' : 'busy'}`, { count: busy.length })}</p>
      <BulkList
        rows={busy.map(({ key, title, unfinished }) => ({ key, title, note: noteOf(unfinished) }))}
      />
      <p>
        {joinSentences([
          ...(isCutOff ? [t('sidebar.bulk.closing.cutOff')] : []),
          ...(isShellCut ? [t('sidebar.bulk.closing.shellCut')] : []),
          ...(losesDraft ? [t('sidebar.bulk.closing.lost.draft')] : []),
          ...(losesQueued ? [t('sidebar.bulk.closing.lost.queued')] : []),
        ])}
      </p>
      {stays !== 'none' && <p>{t(`sidebar.bulk.closing.stays.${stays}`)}</p>}
    </AlertDialog>
  );
}
