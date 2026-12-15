import { screen, within } from '@testing-library/react';
import { expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MessageRow } from './MessageRow';

const SPEC = `## 為什麼\n\n**登入頁**要改版，見 \`SignIn.tsx\`。\n\n${'- 一項\n'.repeat(20)}`;

function row(from: 'leader' | 'user') {
  return renderWithProviders(
    <MessageRow
      id="m1"
      name="後端"
      message={{ kind: 'message', from, text: SPEC, images: [], delivery: null }}
    />,
  );
}

it('reads 駕駛員’s words as Markdown, folded until asked for whole', async () => {
  const { user, container } = row('leader');
  expect(await screen.findByRole('heading', { name: '為什麼' })).toBeInTheDocument();
  expect(screen.getByText('登入頁').tagName).toBe('STRONG');
  expect(container).not.toHaveTextContent('##');
  const bubble = container.querySelector('[data-folded]');
  expect(within(bubble as HTMLElement).getAllByRole('listitem')).toHaveLength(20);
  await user.click(screen.getByRole('button', { name: '顯示全部' }));
  expect(container.querySelector('[data-folded]')).toBeNull();
});

it('leaves the person’s words as they wrote them', async () => {
  const { container } = row('user');
  expect(await screen.findByText(/## 為什麼/)).toBeInTheDocument();
  expect(container.querySelector('strong')).toBeNull();
});

it('names a plugin as who wrote its words, never the person', async () => {
  const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
  const { container } = renderWithProviders(
    <MessageRow
      id="m1"
      name="後端"
      message={{
        kind: 'message',
        from: 'plugin',
        plugin,
        text: '先跑測試',
        images: [],
        delivery: null,
      }}
    />,
  );
  expect(await screen.findByText('插件「Tidy」')).toBeInTheDocument();
  expect(screen.getByText('先跑測試')).toBeInTheDocument();
  expect(screen.queryByText('你')).toBeNull();
  expect(container.querySelector('[data-from="plugin"]')).not.toBeNull();
});
