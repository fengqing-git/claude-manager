// A plugin where the crew's records name it (docs/plugins.md〈協作裡的插件〉): in the app's
// language while it is installed, else by the name it had when it acted, and never as the person.
import type { TFunction } from 'i18next';
import { pluginNameNow } from '@/features/plugins/pluginNames';
import type { PluginActor } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';

/** Its name as the language quotes it; its slug where the name was blank. */
export function pluginName(t: TFunction, plugin: PluginActor): string {
  return nestQuotes(pluginNameNow(plugin), wrapperIn(t('crewRail.quoted', { title: '' })));
}

/** The plugin that did something, as who did it: 插件「Tidy」, or a plugin not named. */
export function pluginWho(t: TFunction, plugin: PluginActor | undefined): string {
  return plugin
    ? t('crew.plugin.named', { name: pluginName(t, plugin) })
    : t('crew.plugin.unnamed');
}
