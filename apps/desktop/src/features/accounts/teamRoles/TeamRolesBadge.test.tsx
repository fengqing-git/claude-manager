import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamRolesBadge } from './TeamRolesBadge';
import { accountRoles, memberHref } from './teamRoles';

describe('where an account serves', () => {
  it('counts its teams and names its roles once each', () => {
    const teams = sampleTeams(Date.now());
    const t = i18n.getFixedT('zh-TW');
    const work = accountRoles(teams, ids.work, t);
    expect(work.teams.map((team) => team.id)).toEqual([teamIds.app, teamIds.work, teamIds.clientA]);
    expect(work.roles).toEqual(['程式設計', '監工']);
    expect(accountRoles(teams, 'nobody', t).teams).toEqual([]);
    expect(memberHref('g1', ids.work)).toBe(`/team?team=g1&tab=members&who=account%3A${ids.work}`);
  });

  it('says so beside the account, and opens the account among its team’s members', async () => {
    const { user, router, unmount } = renderWithProviders(<TeamRolesBadge account={ids.work} />);
    const badge = await screen.findByRole('button', {
      name: '在 3 個團隊擔任：程式設計、監工，在協作頁查看',
    });
    await user.click(badge);
    await waitFor(() => expect(router.state.location.pathname).toBe('/team'));
    expect(router.state.location.search).toMatchObject({
      team: teamIds.app,
      tab: 'members',
      who: `account:${ids.work}`,
    });
    unmount();
  });

  it('shows nothing for an account in no team', async () => {
    const { container, unmount } = renderWithProviders(<TeamRolesBadge account="nobody" />);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(container.querySelector('button')).toBeNull();
    unmount();
  });
});
