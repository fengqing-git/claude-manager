import {
  createHashHistory,
  createRootRouteWithContext,
  createRoute,
  createRouter,
  lazyRouteComponent,
  redirect,
  type SearchSchemaInput,
} from '@tanstack/react-router';
import { OverviewPage } from '@/features/accounts/OverviewPage';
import { type CrewSearch, type CrewSearchInput, parseCrewSearch } from '@/features/crew/crewSearch';
import { parseStep } from '@/features/onboarding/stepIds';
import { isSettingsSection, type SettingsSection } from '@/features/settings/sections';
import {
  parseStoreSearch,
  type StoreSearch,
  type StoreSearchInput,
} from '@/features/store/storeSearch';
import { AppErrorPage, AppErrorWindow } from './AppErrorPage';
import { AppLayout } from './AppLayout';
import { hasLastPlaceFailed, lastPlace } from './lastPlace';
import { MainWindowLayout } from './MainWindowLayout';
import { ReturnPage } from './ReturnPage';
import { RootLayout } from './RootLayout';

interface RouterContext {
  /** The window shows another computer. */
  isLinked: boolean;
}

// The overview is the usual first page; the others load in their own chunks, which keeps
// xterm.js and the first-run flow out of the startup bundle.
const pages = {
  onboarding: lazyRouteComponent(
    () => import('@/features/onboarding/OnboardingPage'),
    'OnboardingPage',
  ),
  workspace: lazyRouteComponent(
    () => import('@/features/workspace/WorkspacePage'),
    'WorkspacePage',
  ),
  proxies: lazyRouteComponent(() => import('@/features/proxies/ProxiesPage'), 'ProxiesPage'),
  folders: lazyRouteComponent(() => import('@/features/folders/FoldersPage'), 'FoldersPage'),
  mcp: lazyRouteComponent(() => import('@/features/mcp/McpPage'), 'McpPage'),
  sshServers: lazyRouteComponent(
    () => import('@/features/sshServers/SshServersPage'),
    'SshServersPage',
  ),
  sshTerminal: lazyRouteComponent(
    () => import('@/features/sshServers/terminal/SshTerminalPage'),
    'SshTerminalPage',
  ),
  team: lazyRouteComponent(() => import('@/features/crew/CrewPage'), 'CrewPage'),
  store: lazyRouteComponent(() => import('@/features/store/StorePage'), 'StorePage'),
  storePlugin: lazyRouteComponent(() => import('@/features/store/detail/PluginPage'), 'PluginPage'),
  settings: lazyRouteComponent(() => import('@/features/settings/SettingsPage'), 'SettingsPage'),
  plugin: lazyRouteComponent(() => import('@/features/plugins/frame/PluginPage'), 'PluginPage'),
  styles: lazyRouteComponent(() => import('@/features/dev/StyleGalleryPage'), 'StyleGalleryPage'),
};

/** Loads every page soon after startup, so navigating never waits and focus can move at once. */
export function preloadPages(): void {
  for (const page of Object.values(pages)) void page.preload?.();
}

// A page that fails to draw gives way to an error page in its place; what holds every page, to one
// that takes the whole window.
const rootRoute = createRootRouteWithContext<RouterContext>()({
  component: RootLayout,
  errorComponent: AppErrorWindow,
});

const mainRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: 'main',
  component: MainWindowLayout,
});

const welcomeRoute = createRoute({
  getParentRoute: () => mainRoute,
  path: '/welcome',
  validateSearch: (search: Record<string, unknown>) => ({ step: parseStep(search.step) }),
  component: pages.onboarding,
});

const shellRoute = createRoute({
  getParentRoute: () => mainRoute,
  id: 'shell',
  component: AppLayout,
});

/** Where the app opens: at the account the person was at when it closed, else at all of them. */
const indexRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/',
  beforeLoad: ({ context }) => {
    if (context.isLinked || !lastPlace()) throw redirect({ to: '/accounts' });
  },
  component: ReturnPage,
});

const overviewRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/accounts',
  component: OverviewPage,
});

const workspaceRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/accounts/$slot',
  params: {
    parse: ({ slot }) => ({ slot: Number(slot) }),
    stringify: ({ slot }) => ({ slot: String(slot) }),
  },
  beforeLoad: ({ params }) => {
    if (!Number.isInteger(params.slot) || params.slot < 1) throw redirect({ to: '/accounts' });
  },
  component: pages.workspace,
});

const proxiesRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/proxies',
  component: pages.proxies,
});

const foldersRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/folders',
  component: pages.folders,
});

const mcpRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/mcp',
  component: pages.mcp,
});

const sshServersRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/ssh',
  component: pages.sshServers,
});

const sshTerminalRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/ssh/terminal',
  component: pages.sshTerminal,
});

const teamRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/team',
  // The project, its mode and what is picked in it (features/crew/crewSearch.ts).
  validateSearch: (search: CrewSearchInput & SearchSchemaInput): CrewSearch =>
    parseCrewSearch(search),
  component: pages.team,
});

const storeRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/store',
  validateSearch: (search: StoreSearchInput & SearchSchemaInput): StoreSearch =>
    parseStoreSearch(search),
  component: pages.store,
});

const storePluginRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/store/$slug',
  component: pages.storePlugin,
});

/** A plugin's page in the content area; the plugin's slug and the page's id name it. */
const pluginRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/plugins/$slug/$page',
  component: pages.plugin,
});

const settingsIndexRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/settings',
  beforeLoad: () => {
    throw redirect({ to: '/settings/$section', params: { section: 'general' } });
  },
});

const settingsRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/settings/$section',
  params: {
    parse: ({ section }): { section: SettingsSection } => ({
      section: isSettingsSection(section) ? section : 'general',
    }),
    stringify: ({ section }) => ({ section }),
  },
  component: pages.settings,
});

const devStylesRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/dev/styles',
  beforeLoad: () => {
    if (!import.meta.env.DEV) throw redirect({ to: '/accounts' });
  },
  component: pages.styles,
});

const routeTree = rootRoute.addChildren([
  mainRoute.addChildren([
    welcomeRoute,
    shellRoute.addChildren([
      indexRoute,
      overviewRoute,
      workspaceRoute,
      proxiesRoute,
      foldersRoute,
      mcpRoute,
      sshServersRoute,
      sshTerminalRoute,
      teamRoute,
      storeRoute,
      storePluginRoute,
      pluginRoute,
      settingsIndexRoute,
      settingsRoute,
      devStylesRoute,
    ]),
  ]),
]);

export function createAppRouter(context: RouterContext = { isLinked: false }) {
  // A page that dies is loaded again at its own address, which may be what it died of.
  if (!context.isLinked && hasLastPlaceFailed()) {
    window.history.replaceState(null, '', '#/accounts');
  }
  return createRouter({
    routeTree,
    context,
    history: createHashHistory(),
    defaultPreload: false,
    notFoundMode: 'root',
    defaultNotFoundComponent: () => null,
    defaultErrorComponent: AppErrorPage,
  });
}

export type AppRouter = ReturnType<typeof createAppRouter>;

declare module '@tanstack/react-router' {
  interface Register {
    router: AppRouter;
  }
}

export { settingsRoute, welcomeRoute, workspaceRoute };
