import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { CodeField, codeDigits } from './CodeField';

function Harness({ onComplete }: { onComplete?: (value: string) => void }) {
  const [value, setValue] = useState('');
  return <CodeField label="驗證碼" value={value} onChange={setValue} onComplete={onComplete} />;
}

describe('the code field', () => {
  it('keeps only digits, six at most', () => {
    expect(codeDigits('驗證碼：123 456')).toBe('123456');
    expect(codeDigits('１２３-４５６７')).toBe('123456');
  });

  it('is one text field that takes typing and reports a complete code', async () => {
    const user = userEvent.setup();
    const onComplete = vi.fn();
    render(<Harness onComplete={onComplete} />);
    const input = screen.getByRole('textbox', { name: '驗證碼' });
    expect(input).toHaveAttribute('autocomplete', 'one-time-code');
    expect(input).toHaveAttribute('inputmode', 'numeric');

    await user.click(input);
    await user.keyboard('12a3');
    expect(input).toHaveValue('123');
    await user.keyboard('{Backspace}');
    expect(input).toHaveValue('12');
    await user.keyboard('3456');
    expect(input).toHaveValue('123456');
    expect(onComplete).toHaveBeenCalledOnce();
    expect(onComplete).toHaveBeenCalledWith('123456');
    // A seventh digit has no cell to go to.
    await user.keyboard('7');
    expect(input).toHaveValue('123456');
  });

  it('takes a pasted code out of any text', async () => {
    const user = userEvent.setup();
    const onComplete = vi.fn();
    render(<Harness onComplete={onComplete} />);
    const input = screen.getByRole('textbox', { name: '驗證碼' });
    await user.click(input);
    await user.paste('你的驗證碼是 654 321，10 分鐘內有效');
    expect(input).toHaveValue('654321');
    expect(onComplete).toHaveBeenCalledWith('654321');
  });
});
