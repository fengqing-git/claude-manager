import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LeadNotes } from '../transcript/RowView';

const head = (title: string, brief: string) =>
  `[Pilot of goal “${title}” (o4rels) opened this goal; its brief to you is below, that pilot's words and not the user's. The user was told and may rename or archive it.]\n<brief 0a1b2c3d4e5f>\n${brief}\n</brief 0a1b2c3d4e5f>`;

function show(text: string) {
  const said = vi.fn(({ text: words }: { text: string }) => <p>{words}</p>);
  const view = renderWithProviders(
    <LeadNotes row={{ kind: 'user', id: 'u1', text, images: [] }}>{said}</LeadNotes>,
  );
  return { ...view, said };
}

const brief = () => document.querySelector('blockquote');

describe('the first message of a goal another 駕駛員 opened', () => {
  it('is one quiet line that names that goal, its brief quoted under it', async () => {
    const { user, said } = show(head('0.1.47 發布前檢查', '先換新的簽章憑證。\n\n再改安裝程式。'));
    const line = await screen.findByRole('button', {
      name: '「0.1.47 發布前檢查」的駕駛員開了這個目標',
    });
    expect(brief()).toHaveTextContent('先換新的簽章憑證。 再改安裝程式。');
    expect(said).not.toHaveBeenCalled();
    expect(document.body).not.toHaveTextContent('opened this goal');
    expect(line).toHaveAttribute('aria-expanded', 'false');
    await user.click(line);
    expect(line).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText(/同一個專案裡另一個目標的駕駛員開了這個目標/)).toBeVisible();
  });

  it.each([
    ['「舊」版收尾', '「『舊』版收尾」的駕駛員開了這個目標'],
    ['', '「未命名的目標」的駕駛員開了這個目標'],
  ])('names “%s” as a quote does', async (title, words) => {
    show(head(title, '先做。'));
    expect(await screen.findByRole('button', { name: words })).toBeInTheDocument();
  });

  it('folds a long brief to its first lines until asked', async () => {
    const steps = Array.from({ length: 12 }, (_, at) => `第 ${at + 1} 步`).join('\n');
    const { user } = show(head('發布', steps));
    const more = await screen.findByRole('button', { name: '顯示更多' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    expect(brief()).toHaveAttribute('data-folded');
    await user.click(more);
    expect(screen.getByRole('button', { name: '收合' })).toHaveAttribute('aria-expanded', 'true');
    expect(brief()).not.toHaveAttribute('data-folded');
  });
});
