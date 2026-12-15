import type { InstalledPlugin, OfferState, PluginSupport } from '../types';

interface Offer {
  maintenance: boolean;
  support: PluginSupport;
}

/**
 * What a plugin's button offers here. Installed plugins keep working through maintenance and
 * support changes, so what this computer has comes first; a newer version may lift a block.
 */
export function pluginStateOf(offer: Offer, installed: InstalledPlugin | undefined): OfferState {
  if (installed) return installed.update ? 'update' : installed.blocked ? 'blocked' : 'installed';
  if (offer.maintenance) return 'maintenance';
  if (offer.support === 'needsNewerApp') return 'needsNewerApp';
  if (offer.support === 'unsupported') return 'unsupported';
  return 'get';
}

/** Whether pressing the button starts something. */
export function isOffered(state: OfferState): boolean {
  return state === 'get' || state === 'update';
}
