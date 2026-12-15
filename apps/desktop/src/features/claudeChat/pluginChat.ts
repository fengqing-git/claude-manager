// A conversation a plugin opened, as a tab shows it: its host says which plugin's it is, whether
// the background service still keeps it for the plugin or the tab took it up. The plugin's words
// in it go under the plugin's name, and what nobody may change in it shows as it is.
import { useCallback, useMemo, useSyncExternalStore } from 'react';
import { beginsAsPluginWords, pluginWords } from '@/features/plugins/pluginWords';
import { chatHostOf, onHeldHostChange } from '@/features/terminal/chatHosts';
import { pluginOfRecord } from '@/features/terminal/pluginHandBack';
import type { PluginActor } from '@/ipc/types';

/** The plugin that opened the conversation the tab shows; null for any other. */
export function useTabPlugin(tabId: string): PluginActor | null {
  const subscribe = useCallback(
    (changed: () => void) => onHeldHostChange((tab) => tab === tabId && changed()),
    [tabId],
  );
  const host = useSyncExternalStore(subscribe, () => chatHostOf(tabId));
  return useMemo(() => (host ? pluginOfRecord(host.record) : null), [host]);
}

/**
 * Whether the person sent something in the conversation: any message that is not the plugin's
 * marked words. From then on it is theirs for good, as the background service rules
 * (`plugin_chats.rs`): the plugin reads none of it, and a closing tab keeps it.
 */
export function isTakenOver(items: readonly { kind: string; text?: string }[]): boolean {
  return items.some(
    (item) =>
      item.kind === 'user' &&
      typeof item.text === 'string' &&
      pluginWords(item.text) === null &&
      !beginsAsPluginWords(item.text),
  );
}
