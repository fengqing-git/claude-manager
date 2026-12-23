import styles from '../ChatTranscript.module.css';
import type { ToolItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { FindScopeContext } from '../find/findReveal';
import { ToolGroup } from '../ToolGroup';
import { TaskLine } from '../tasks/TaskLine';

/**
 * Work that lives in the tasks panel, as one line that leads there. The panel lists nothing of a
 * conversation read from its record: there the calls say themselves what became of them.
 */
export function TasksRow({ tabId, tools }: { tabId: string; tools: readonly ToolItem[] }) {
  const isListed = useChatStore((state) => {
    const tasks = state.chats[tabId]?.tasks ?? [];
    return tools.some(({ id }) => tasks.some((task) => task.id === id));
  });
  const ids = tools.map((tool) => tool.id);
  // One that has just started is about to be listed.
  if (!isListed && tools.every((tool) => tool.state !== 'running')) {
    return <ToolGroup entries={tools} tools={tools} />;
  }
  return (
    <div className={styles.itemFrame} data-item-id={ids.join(' ')}>
      <FindScopeContext.Provider value={ids}>
        <TaskLine tabId={tabId} tools={tools} />
      </FindScopeContext.Provider>
    </div>
  );
}
