import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DueLine } from './DueLine';

const MINUTE = 60_000;
/** Half a minute over, so that a whole minute is said however long the test takes. */
const fromNow = (minutes: number) =>
  new Date(Date.now() + minutes * MINUTE + MINUTE / 2).toISOString();

async function lineOf(props: Parameters<typeof DueLine>[0]) {
  const view = renderWithProviders(
    <div data-testid="card">
      <DueLine {...props} />
    </div>,
  );
  const card = await screen.findByTestId('card');
  return { view, line: card.firstElementChild as HTMLElement | null };
}

describe('how soon 駕駛員 needs an answer', () => {
  it('says the urgency and by when, in amber as it nears and in red once it passed', async () => {
    const later = await lineOf({ urgency: 'high', due: fromNow(25), at: fromNow(-10) });
    expect(later.line).toHaveTextContent(/^緊急期限 .+，還有 25 分鐘$/);
    expect(later.line).toHaveAttribute('data-stage', 'later');
    later.view.unmount();

    const soon = await lineOf({ due: fromNow(5), at: fromNow(-60) });
    expect(soon.line).toHaveTextContent(/^期限 .+，還有 5 分鐘$/);
    expect(soon.line).toHaveAttribute('data-stage', 'soon');
    soon.view.unmount();

    const passed = await lineOf({ urgency: 'low', due: fromNow(-11), at: fromNow(-60) });
    expect(passed.line).toHaveTextContent(/^不急期限 .+，已超過 10 分鐘$/);
    expect(passed.line).toHaveAttribute('data-stage', 'overdue');
    passed.view.unmount();
  });

  it('says nothing of a question of normal urgency without a due time', async () => {
    const { view, line } = await lineOf({ urgency: 'normal', at: fromNow(-5) });
    expect(line).toBeNull();
    view.unmount();
  });
});
