import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { StoreComment, StoreCommentPage, StoreReviewPage } from '@/ipc/types';
import { clips } from '@/test/cssRules';
import { renderWithProviders } from '@/test/renderWithProviders';
import commentCss from './Comment.module.css?raw';
import composerCss from './Composer.module.css?raw';
import { calmMarks } from './memberText';
import { PluginCommunity } from './PluginCommunity';
import { PluginRatings } from './PluginRatings';
import reviewsCss from './ReviewsSheet.module.css?raw';

const ZALGO = `Z${'\u0336\u0315\u0361\u0322'.repeat(12)}algo`;
const MARKUP =
  '<img src=x onerror=alert(1)> [看這裡](https://example.com) **粗體** <script>x()</script>';

const STRANGER = { id: 'a0b1c2d3-0000-4000-8000-000000000001', name: `${ZALGO}${MARKUP}` };

function strangerComment(): StoreComment {
  return {
    id: 'c0ffee00-0000-4000-8000-000000000001',
    root: null,
    state: 'visible',
    author: { ...STRANGER, isAuthor: false, stars: 4 },
    text: `${ZALGO}\n${MARKUP}`,
    replyTo: null,
    mine: false,
    likes: 3,
    liked: false,
    replies: 0,
    authorReplied: false,
    pinned: false,
    createdAt: new Date().toISOString(),
  };
}

/** A store that answers `method` with `answer`, and everything else as the mock does. */
function answering(method: string, answer: unknown): MockConnection {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (name: string, params: unknown) =>
    name === method
      ? answer
      : call(name as never, params as never)) as typeof connection.client.call;
  return connection;
}

function expectNoMarkup(container: HTMLElement) {
  expect(container.querySelector('img, a, strong, em, script, b')).toBeNull();
}

describe('what other people wrote', () => {
  it('shows a comment and its writer’s name as plain text, each kept to its own box', async () => {
    const page: StoreCommentPage = { items: [strangerComment()], next: null };
    const connection = answering('store.comments', page);
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />, {
      connection,
    });

    const article = await screen.findByRole('article', { name: `${STRANGER.name} 的留言` });
    const text = within(article).getByText(
      (_, element) => element?.tagName === 'P' && element.textContent === `${ZALGO}\n${MARKUP}`,
    );
    expect(text).toHaveClass('text');
    expect(clips(commentCss, '.text')).toBe(true);
    expect(within(article).getByText(STRANGER.name)).toHaveClass('name');
    expect(clips(commentCss, '.name')).toBe(true);
    expectNoMarkup(article);

    await user.click(within(article).getByRole('button', { name: `回覆 ${STRANGER.name}` }));
    const chip = screen.getByText(`@${STRANGER.name}`);
    expect(chip.tagName).toBe('B');
    expect(clips(composerCss, '.replyChip b')).toBe(true);
    unmount();
  });

  it('shows a written rating and its writer’s name as plain text, each kept to its own box', async () => {
    const at = new Date().toISOString();
    const page: StoreReviewPage = {
      items: [
        {
          user: STRANGER,
          stars: 2,
          text: `${MARKUP}${ZALGO}`,
          mine: false,
          createdAt: at,
          updatedAt: at,
        },
      ],
      next: null,
    };
    const connection = answering('store.ratings', page);
    const { user, unmount } = renderWithProviders(<PluginRatings slug="quota-radar" />, {
      connection,
    });
    await user.click(await screen.findByRole('button', { name: '查看所有評價' }));
    const sheet = await screen.findByRole('dialog', { name: '評價' });
    const text = await within(sheet).findByText(`${MARKUP}${ZALGO}`);
    expect(text).toHaveClass('text');
    expect(clips(reviewsCss, '.text')).toBe(true);
    expect(within(sheet).getByText(STRANGER.name)).toHaveClass('name');
    expect(clips(reviewsCss, '.name')).toBe(true);
    expectNoMarkup(within(sheet).getByRole('list', { name: '評價' }));
    unmount();
  });

  it('calms piled-up marks for places that cannot clip, and leaves real languages alone', () => {
    expect(calmMarks(ZALGO)).not.toMatch(/\p{M}{5}/u);
    expect(calmMarks(ZALGO).startsWith('Z\u0336\u0315\u0361\u0322')).toBe(true);
    for (const words of ['Tie\u0302\u0301ng Vie\u0323\u0302t', 'हिन्दी', 'שָׁלוֹם', 'ཀྵྐྵ', '外掛名稱']) {
      expect(calmMarks(words)).toBe(words);
    }
  });
});
