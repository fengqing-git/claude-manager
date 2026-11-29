import { screen, within } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { WorkKind } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { KindPicker, movedKind } from './KindPicker';

function Picker({ start, onChange }: { start: WorkKind[]; onChange: (kinds: WorkKind[]) => void }) {
  const [kinds, setKinds] = useState(start);
  return (
    <KindPicker
      label="Codex 擅長的工作"
      value={kinds}
      onChange={(next) => {
        setKinds(next);
        onChange(next);
      }}
    />
  );
}

describe('the kind picker', () => {
  it('moves a kind within its list', () => {
    expect(movedKind(['algorithm', 'backend', 'data'], 2, 0)).toEqual([
      'data',
      'algorithm',
      'backend',
    ]);
    expect(movedKind(['algorithm', 'backend'], 0, 5)).toEqual(['backend', 'algorithm']);
  });

  it('reorders with Option and an arrow, takes one out with Delete, the focus staying', async () => {
    const onChange = vi.fn();
    const view = renderWithProviders(
      <Picker start={['algorithm', 'performance', 'backend']} onChange={onChange} />,
    );
    const group = await screen.findByRole('group', { name: 'Codex 擅長的工作' });
    const backend = within(group).getByRole('button', { name: '後端，第 3 個，共 3 個' });
    backend.focus();
    await view.user.keyboard('{Alt>}{ArrowLeft}{/Alt}');
    expect(onChange).toHaveBeenLastCalledWith(['algorithm', 'backend', 'performance']);
    expect(within(group).getByRole('button', { name: '後端，第 2 個，共 3 個' })).toHaveFocus();
    await view.user.keyboard('{Delete}');
    expect(onChange).toHaveBeenLastCalledWith(['algorithm', 'performance']);
    expect(within(group).getByRole('button', { name: '效能，第 2 個，共 2 個' })).toHaveFocus();
  });

  it('adds what the list offers at the end, each with what it covers', async () => {
    const onChange = vi.fn();
    const view = renderWithProviders(<Picker start={['algorithm']} onChange={onChange} />);
    await view.user.click(await screen.findByRole('button', { name: 'Codex 擅長的工作：加入' }));
    const option = await screen.findByRole('menuitemcheckbox', { name: /^除錯/ });
    expect(option).toHaveTextContent('重現問題並找出原因');
    await view.user.click(option);
    expect(onChange).toHaveBeenLastCalledWith(['algorithm', 'debugging']);
  });
});
