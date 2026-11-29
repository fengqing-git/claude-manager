import {
  createHashHistory,
  createRootRoute,
  createRoute,
  createRouter,
  lazyRouteComponent,
  redirect,
  type SearchSchemaInput,
} from '@tanstack/react-router';
import { OverviewPage } from '@/features/accounts/OverviewPage';
import { parseStep } from '@/features/onboarding/stepIds';
import { isSettingsSection, type SettingsSection } from '@/features/settings/sections';
import {
  parseTeamsSearch,
  type TeamsSearch,
  type TeamsSearchInput,
} from '@/features/teams/teamsSearch';
import { AppLayout } from './AppLayout';
import { MainWindowLayout } from './MainWindowLayout';
import { RootLayout } from './RootLayout';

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
  team: lazyRouteComponent(() => import('@/features/teams/TeamsPage'), 'TeamsPage'),
  settings: lazyRouteComponent(() => import('@/features/settings/SettingsPage'), 'SettingsPage'),
  styles: lazyRouteComponent(() => import('@/features/dev/StyleGalleryPage'), 'StyleGalleryPage'),
};

/** Loads every page soon after startup, so navigating never waits and focus can move at once. */
export function preloadPages(): void {
  for (const page of Object.values(pages)) void page.preload?.();
}

const rootRoute = createRootRoute({ component: RootLayout });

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

const indexRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/',
  beforeLoad: () => {
    throw redirect({ to: '/accounts' });
  },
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
  // The team, its view and what is picked in it (features/teams/teamsSearch.ts).
  validateSearch: (search: TeamsSearchInput & SearchSchemaInput): TeamsSearch =>
    parseTeamsSearch(search as Record<string, unknown>),
  component: pages.team,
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
      settingsIndexRoute,
      settingsRoute,
      devStylesRoute,
    ]),
  ]),
]);

export function createAppRouter() {
  return createRouter({
    routeTree,
    history: createHashHistory(),
    defaultPreload: false,
    notFoundMode: 'root',
    defaultNotFoundComponent: () => null,
  });
}

export type AppRouter = ReturnType<typeof createAppRouter>;

declare module '@tanstack/react-router' {
  interface Register {
    router: AppRouter;
  }
}

export { settingsRoute, welcomeRoute, workspaceRoute };
