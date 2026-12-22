import { useEffect, useState } from 'react';
import { InUseDialog } from '@/features/claudeChat/history/InUseDialog';
import { StartAccountDialog } from '@/features/sidebar/SidebarDialogs';
import type { ConversationNode } from '@/features/sidebar/sidebarTree';
import { useSidebarData } from '@/features/sidebar/useSidebarData';
import { useSidebarOpen } from '@/features/sidebar/useSidebarOpen';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useConversationIndex } from '@/ipc/queries';
import type { ChatRef, InstanceView } from '@/ipc/types';
import { findTab } from './findTab';
import { useAccountPage } from './useAccountPage';
import { useOnce } from './useOnce';

/** A conversation's row in its account's list. */
interface Row {
  node: ConversationNode;
  title: string;
}

/** Looks for the row until the list has it or, read anew, has not. */
function RowFinder({
  view,
  session,
  onEnd,
}: {
  view: InstanceView;
  session: string;
  onEnd: (found: Row | 'done') => void;
}) {
  const { tree, titles } = useSidebarData(view);
  const { isFetchedAfterMount, isFetching } = useConversationIndex(view.instance.id);
  const node = tree.byKey.get(session);
  const title = titles.get(session)?.title ?? '';
  const isRead = isFetchedAfterMount && !isFetching;
  useEffect(() => {
    if (node?.kind === 'conversation') onEnd({ node, title });
    else if (isRead) onEnd('done');
  }, [node, title, isRead, onEnd]);
  return null;
}

/** Opens the row as a click on it does, asking the same first. */
function RowOpener({ view, row }: { view: InstanceView; row: Row }) {
  const opener = useSidebarOpen(view);
  useOnce(() => opener.open(row.node));
  return (
    <>
      <StartAccountDialog
        view={view}
        title={row.title}
        isOpen={opener.starting !== null}
        onStart={opener.confirmStart}
        onCancel={opener.cancelStart}
      />
      <InUseDialog
        places={opener.places}
        onFork={opener.forkInstead}
        onTakeOver={opener.takeOver}
        onDismiss={opener.dismissPlaces}
      />
    </>
  );
}

/**
 * A conversation on its account's page: its tab comes on screen, else it is taken up from its row
 * in the account's list. One that is gone leaves the account's page as it is.
 */
export function ChatPlace({ chat }: { chat: ChatRef }) {
  const client = useDaemon();
  const view = useAccountPage(chat.instance);
  const slot = view?.instance.slot;
  const [step, setStep] = useState<'tab' | 'row' | 'done' | Row>('tab');
  useEffect(() => {
    if (step !== 'tab' || slot === undefined) return;
    let isWanted = true;
    void findTab(client, slot, chat).then((tab) => {
      if (!isWanted) return;
      if (tab) useTerminalStore.getState().activateTab(slot, tab);
      setStep(tab ? 'done' : 'row');
    });
    return () => {
      isWanted = false;
    };
  }, [step, client, slot, chat]);
  if (!view || step === 'tab' || step === 'done') return null;
  if (step === 'row') return <RowFinder view={view} session={chat.session} onEnd={setStep} />;
  return <RowOpener view={view} row={step} />;
}
