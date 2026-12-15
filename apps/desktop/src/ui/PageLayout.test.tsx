import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PageLayout } from './PageLayout';
import layoutCss from './PageLayout.module.css?raw';

describe('PageLayout', () => {
  it('keeps hidden text inside the scrolling area, so the window itself never scrolls', async () => {
    const { unmount } = renderWithProviders(
      <PageLayout header={<h1>標題</h1>}>
        <p className="visually-hidden">只念給螢幕閱讀器聽</p>
      </PageLayout>,
    );
    const spoken = await screen.findByText('只念給螢幕閱讀器聽');
    expect(spoken.closest('.scroller')).not.toBeNull();
    expect(layoutCss.replace(/\/\*[\s\S]*?\*\//g, '')).toMatch(
      /(^|\})\s*\.scroller\s*\{[^}]*\bposition:\s*relative;/,
    );
    unmount();
  });
});
