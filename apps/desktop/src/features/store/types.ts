import type { PublisherTier, StoreCategory } from '@/ipc/types';

export type {
  InstalledPlugin,
  InstalledPlugins,
  PluginAbilities,
  PluginAbility,
  PluginBlock,
  PluginKind,
  PluginPhase,
  PluginPreview,
  PluginProgress,
  PluginSupport,
  StoreCatalog,
  StoreCategory,
  StoreListing,
  StorePluginPage,
  StoreStatus,
  StoreVersion,
} from '@/ipc/types';

/** Who made a plugin: 官方, 合作方 or 第三方. */
export type DeveloperTier = PublisherTier;

export const STORE_CATEGORIES: readonly StoreCategory[] = [
  'productivity',
  'chat',
  'accounts',
  'network',
  'developer-tools',
  'data',
  'appearance',
  'collaboration',
];

export function isStoreCategory(value: unknown): value is StoreCategory {
  return typeof value === 'string' && (STORE_CATEGORIES as readonly string[]).includes(value);
}

/** What a plugin's button offers on this computer. */
export type OfferState =
  | 'get'
  | 'update'
  | 'installed'
  | 'maintenance'
  | 'needsNewerApp'
  | 'unsupported'
  | 'blocked';
