import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { DeveloperTier } from '../types';
import { AuthorBadge, DeveloperBadge, KindTag } from '.';

const TIERS = [
  ['official', '官方', '由 Claude Manager 團隊開發與維護'],
  ['partner', '合作方', '由 Claude Manager 的合作方開發與維護'],
  ['regular', '第三方', '由其他開發者開發與維護'],
] as const;

const KINDS = [
  ['app', 'App 級', '裝在 App 裡，不綁定帳號'],
  ['account', '帳號級', '裝到選定的帳號裡'],
] as const;

/** The drawing of the one icon in a badge, kept from screen readers, to tell icons apart. */
function drawingOf(badge: HTMLElement): string {
  const icons = badge.querySelectorAll('svg');
  expect(icons).toHaveLength(1);
  const [icon] = icons;
  expect(icon).toHaveAttribute('aria-hidden', 'true');
  return icon?.innerHTML ?? '';
}

describe('the developer badge', () => {
  it.each(TIERS)(
    'shows the %s identity in words and names it to screen readers',
    async (tier, word) => {
      renderWithProviders(<DeveloperBadge tier={tier} />);
      const badge = await screen.findByRole('img', { name: `開發者：${word}` });
      expect(badge).toHaveTextContent(word);
      expect(badge).toHaveAttribute('data-tier', tier);
    },
  );

  it('reads an identity this version doesn’t know as the plain one', async () => {
    renderWithProviders(<DeveloperBadge tier={'verified' as DeveloperTier} />);
    const badge = await screen.findByRole('img', { name: '開發者：第三方' });
    expect(badge).toHaveAttribute('data-tier', 'regular');
  });

  it('gives each identity an icon of its own', async () => {
    renderWithProviders(TIERS.map(([tier]) => <DeveloperBadge key={tier} tier={tier} />));
    const badges = await Promise.all(
      TIERS.map(([, word]) => screen.findByRole('img', { name: `開發者：${word}` })),
    );
    expect(new Set(badges.map(drawingOf)).size).toBe(TIERS.length);
  });

  it('stays out of the tab order unless asked in', async () => {
    renderWithProviders(
      <>
        <DeveloperBadge tier="official" />
        <DeveloperBadge tier="partner" isTabbable />
      </>,
    );
    const quiet = await screen.findByRole('img', { name: '開發者：官方' });
    expect(quiet).toHaveAttribute('tabindex', '-1');
    expect(screen.getByRole('img', { name: '開發者：合作方' })).toHaveAttribute('tabindex', '0');
  });

  it.each(TIERS)('says what the %s identity means when focused', async (tier, _, hint) => {
    const { user } = renderWithProviders(<DeveloperBadge tier={tier} isTabbable />);
    await screen.findByRole('img');
    await user.tab();
    expect(await screen.findByRole('tooltip')).toHaveTextContent(hint);
  });

  it('names the identity before what it means at the head of a page', async () => {
    const { user } = renderWithProviders(
      <DeveloperBadge tier="partner" size="medium" isTabbable isDetailed />,
    );
    const badge = await screen.findByRole('img', { name: '開發者：合作方' });
    expect(badge).toHaveAttribute('data-size', 'medium');
    await user.tab();
    const tooltip = await screen.findByRole('tooltip');
    expect(tooltip.textContent).toMatch(/合作方插件.*由 Claude Manager 的合作方開發與維護/);
  });
});

describe('the kind tag', () => {
  it.each(KINDS)(
    'shows the %s kind in words and names it to screen readers',
    async (kind, word) => {
      renderWithProviders(<KindTag kind={kind} />);
      const tag = await screen.findByRole('img', { name: word });
      expect(tag).toHaveTextContent(word);
      expect(tag).toHaveAttribute('data-kind', kind);
    },
  );

  it('gives each kind an icon of its own', async () => {
    renderWithProviders(KINDS.map(([kind]) => <KindTag key={kind} kind={kind} />));
    const tags = await Promise.all(
      KINDS.map(([, word]) => screen.findByRole('img', { name: word })),
    );
    expect(new Set(tags.map(drawingOf)).size).toBe(KINDS.length);
  });

  it('draws its icons apart from the developer identities’ icons', async () => {
    renderWithProviders(
      <>
        {TIERS.map(([tier]) => (
          <DeveloperBadge key={tier} tier={tier} />
        ))}
        {KINDS.map(([kind]) => (
          <KindTag key={kind} kind={kind} />
        ))}
      </>,
    );
    await screen.findByRole('img', { name: 'App 級' });
    const drawings = screen.getAllByRole('img').map(drawingOf);
    expect(new Set(drawings).size).toBe(TIERS.length + KINDS.length);
  });

  it.each(KINDS)('says where the %s kind goes when focused', async (kind, _, hint) => {
    const { user } = renderWithProviders(<KindTag kind={kind} isTabbable />);
    await screen.findByRole('img');
    await user.tab();
    expect(await screen.findByRole('tooltip')).toHaveTextContent(hint);
  });

  it('keeps only its icon when short of room, and its word moves to the tooltip', async () => {
    const { user } = renderWithProviders(<KindTag kind="app" isCompact isTabbable />);
    const tag = await screen.findByRole('img', { name: 'App 級' });
    expect(tag).toHaveTextContent(/^$/);
    expect(tag.querySelector('svg')).not.toBeNull();
    await user.tab();
    expect(await screen.findByRole('tooltip')).toHaveTextContent('App 級：裝在 App 裡，不綁定帳號');
  });
});

describe('the author badge', () => {
  it('marks the developer’s own words with 作者, read out as shown', async () => {
    renderWithProviders(<AuthorBadge />);
    const badge = await screen.findByText('作者');
    expect(badge).toHaveAttribute('data-size', 'small');
    expect(badge.closest('[aria-hidden="true"]')).toBeNull();
  });

  it('comes in the larger size as well', async () => {
    renderWithProviders(<AuthorBadge size="medium" />);
    expect(await screen.findByText('作者')).toHaveAttribute('data-size', 'medium');
  });

  it('can say it another way, as under a comment the developer answered', async () => {
    renderWithProviders(<AuthorBadge>作者已回覆</AuthorBadge>);
    expect(await screen.findByText('作者已回覆')).toHaveAttribute('data-size', 'small');
    expect(screen.queryByText('作者')).toBeNull();
  });
});
