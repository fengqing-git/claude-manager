// A conversation a plugin opened and a tab took up goes back to the plugin when the tab closes:
// the background service runs it on as the plugin's again (`plugin_chats.rs`), the list still
// shows it as the plugin's, and the notice that says so lets the person end it there and then.
import { pluginNameNow, quotedIn } from '@/features/plugins/pluginNames';
import { i18n } from '@/i18n';
import type { ApiError, ChatHost, ChatRecord, PluginActor } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import type { HostClient } from './chatHosts';
import { giveBack } from './handBack';
import { readHostRecord, readPluginActor } from './hostRecord';

/** The record the background service gives a host it makes for `plugin`'s conversation. */
export function pluginRecord(plugin: PluginActor): ChatRecord {
  return { madeFor: 'plugin', plugin: { id: plugin.id, slug: plugin.slug, name: plugin.name } };
}

/** The plugin the background service made the host for; null for a host of anyone else's. */
export function madeForPlugin(record: ChatRecord): PluginActor | null {
  return record.madeFor === 'plugin' ? readPluginActor(record.plugin) : null;
}

/** The plugin whose conversation a host holds: one made for it, or one a tab took up from it. */
export function pluginOfRecord(record: ChatRecord): PluginActor | null {
  const kept = madeForPlugin(record);
  if (kept) return kept;
  const tab = readHostRecord(record);
  return tab?.origin === 'plugin' ? (tab.plugin ?? null) : null;
}

/**
 * The tab is gone; its conversation goes on for the plugin, as the notice says. One the person
 * took over (an answer they gave in it, which no message of theirs shows) is theirs: the service
 * keeps it from the plugin, and it ends with the tab.
 */
export function giveBackToPlugin(
  client: HostClient,
  host: ChatHost,
  plugin: PluginActor,
  title: string | null,
  endIt: () => void,
): void {
  const refused = (error: ApiError) => {
    if (error.params?.reason === 'taken_over') endIt();
  };
  void giveBack(client, host, pluginRecord(plugin), refused).then((isGiven) => {
    if (!isGiven) return;
    const heading = (name: string) => i18n.t('sidebar.plugin.handedBack.title', { name });
    showToast({
      title: heading(quotedIn(heading(''), pluginNameNow(plugin))),
      description: title
        ? i18n.t('sidebar.plugin.handedBack.body', { title })
        : i18n.t('sidebar.plugin.handedBack.bodyUntitled'),
      action: { label: i18n.t('sidebar.plugin.handedBack.end'), onAction: endIt },
    });
  });
}
