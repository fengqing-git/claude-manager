import type { Methods } from '../../methods';
import type { MockPlugins } from '../plugins';
import type { MockRuntime } from '../runtime';
import { pluginInstall, pluginPreview } from './pluginInstall';
import {
  MockStoreState,
  type StoreCommunityNumbers,
  type StoreFlag,
  storeFlagsFromUrl,
} from './state';
import { storeCatalog } from './storeCatalog';
import { storeImage, storePlugin, storeReleaseNotes, storeStatus } from './storePlugin';

export { communityModeOf, type StoreFlag, storeFlagsFromUrl } from './state';

type Handlers<M extends keyof Methods> = {
  [K in M]: (params: Methods[K]['params']) => Methods[K]['result'] | Promise<Methods[K]['result']>;
};

/**
 * The sample store: its catalog, plugin pages and pictures, and the install panel's work. What
 * it installs goes on `plugins`, the installed list's mock, and its counts come from `community`.
 */
export class MockStore {
  private readonly state: MockStoreState;

  constructor(
    runtime: MockRuntime,
    plugins: MockPlugins,
    community: StoreCommunityNumbers | null = null,
    flags: ReadonlySet<StoreFlag> = storeFlagsFromUrl(),
    isSignedIn: () => boolean = () => true,
  ) {
    this.state = new MockStoreState(runtime, plugins, community, flags, isSignedIn);
  }

  handlers(): Handlers<
    | 'store.status'
    | 'store.catalog'
    | 'store.plugin'
    | 'store.image'
    | 'store.releaseNotes'
    | 'plugin.preview'
    | 'plugin.install'
  > {
    return {
      'store.status': storeStatus(this.state),
      'store.catalog': storeCatalog(this.state),
      'store.plugin': storePlugin(this.state),
      'store.image': storeImage(this.state),
      'store.releaseNotes': storeReleaseNotes(this.state),
      'plugin.preview': pluginPreview(this.state),
      'plugin.install': pluginInstall(this.state),
    };
  }
}
