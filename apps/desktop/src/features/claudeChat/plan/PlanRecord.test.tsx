import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PlanRecord } from './PlanRecord';

describe('the record of an answered plan', () => {
  it('starts folded, opens to the plan, and folds again with the plan kept', async () => {
    const { user } = renderWithProviders(
      <PlanRecord
        head="計畫 · 已核准"
        input={{ plan: '## Steps\n1. first step' }}
        onLink={vi.fn()}
      />,
    );
    const head = await screen.findByRole('button', { name: '計畫 · 已核准' });
    expect(head).toHaveAttribute('aria-expanded', 'false');
    expect(head).not.toHaveAttribute('aria-controls');
    expect(screen.queryByRole('heading', { name: 'Steps' })).toBeNull();

    await user.click(head);
    expect(head).toHaveAttribute('aria-expanded', 'true');
    const body = document.getElementById(head.getAttribute('aria-controls') ?? '');
    expect(body).toContainElement(screen.getByRole('heading', { name: 'Steps' }));
    expect(screen.getByText('first step')).toBeInTheDocument();

    await user.click(head);
    expect(screen.queryByText('first step')).toBeNull();
    await user.click(head);
    expect(screen.getByText('first step')).toBeInTheDocument();
  });

  it('shows what the person wants changed, with the plan folded or none kept', async () => {
    const view = (input: unknown) => (
      <PlanRecord head="計畫 · 繼續規劃" note="把第 2 步拆小" input={input} onLink={vi.fn()} />
    );
    const { unmount } = renderWithProviders(view({ plan: '1. first step' }));
    expect(await screen.findByText('把第 2 步拆小')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '計畫 · 繼續規劃' })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
    unmount();
    renderWithProviders(view({}));
    expect(await screen.findByText('把第 2 步拆小')).toBeInTheDocument();
  });

  it('is a plain line when there is no plan to keep', async () => {
    renderWithProviders(
      <PlanRecord head="計畫 · 繼續規劃" input={{ plan: '  ' }} onLink={vi.fn()} />,
    );
    expect(await screen.findByText('計畫 · 繼續規劃')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });
});
