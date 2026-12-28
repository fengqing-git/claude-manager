import { Puzzle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { quotedIn, usePluginNames } from '@/features/plugins/pluginNames';
import type { PluginActor } from '@/ipc/types';
import { ICON_XS } from '../kit/icons';
import { useTabPlugin } from '../pluginChat';
import styles from './PluginSaid.module.css';

/**
 * What a plugin told Claude, as the daemon marked it: where prompts sit, but in a quiet bubble
 * under the plugin's name, never as the person's. In a conversation the plugin opened it goes by
 * the name the app gives that plugin now; elsewhere by the name the marks carry.
 */
export function PluginSaid({
  tabId,
  id,
  said,
}: {
  tabId: string;
  /** Left out inside a row that holds several messages. */
  id?: string | undefined;
  said: { plugin: PluginActor; text: string };
}) {
  const { t } = useTranslation();
  const opener = useTabPlugin(tabId);
  const nameOf = usePluginNames();
  const name = nameOf(opener ?? said.plugin);
  const speaker = t('chat.plugin.says', {
    name: quotedIn(t('chat.plugin.says', { name: '' }), name),
  });
  return (
    <div className={styles.said} data-item-id={id} data-from="plugin">
      <p className={styles.speaker} title={speaker}>
        <Puzzle {...ICON_XS} />
        <span className={styles.who}>{speaker}</span>
      </p>
      {said.text && <div className={styles.bubble}>{said.text}</div>}
    </div>
  );
}
