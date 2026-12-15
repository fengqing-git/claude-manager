/** Cache keys of developer mode; `plugin.devChanged` keeps the status current. */
export const devKeys = {
  all: ['plugins', 'dev'] as const,
  status: ['plugins', 'dev', 'status'] as const,
  /** Builds started from this window, so a result outlives the page that asked. */
  build: ['plugins', 'dev', 'build'] as const,
  /** A first build's install panel, until it is installed or put away. */
  preview: ['plugins', 'dev', 'preview'] as const,
  /** The failed build the person put away, by its id. */
  dismissed: ['plugins', 'dev', 'dismissed'] as const,
  /** A plugin's log as the developer page follows it, by the plugin's id. */
  logs: (plugin: string) => ['plugins', 'dev', 'logs', plugin] as const,
  /** What a plugin did and costs, polled while the developer page shows it. */
  usage: (plugin: string) => ['plugins', 'dev', 'usage', plugin] as const,
  /** A member's newest application to be a developer at the store, by the member's id. */
  application: (member: string) => ['plugins', 'dev', 'application', member] as const,
  /** A developer's keys, by the member's id: what the store lists, never a key itself. */
  keys: (member: string) => ['plugins', 'dev', 'keys', member] as const,
  /** A developer's links and picture as the store keeps them, by the member's id. */
  profile: (member: string) => ['plugins', 'dev', 'profile', member] as const,
};
