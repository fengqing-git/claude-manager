import { render } from '@testing-library/react';
import { expect, it } from 'vitest';
import type { Provider } from '@/ipc/types';
import { ProviderIcon } from './ProviderIcon';

const PROVIDERS: Provider[] = ['claude', 'codex', 'antigravity'];

it('draws each agent with a line icon of the app’s own, no two alike', () => {
  const drawn = PROVIDERS.map((provider) => {
    const { container } = render(<ProviderIcon provider={provider} />);
    const icon = container.querySelector('svg.lucide');
    expect(icon).toHaveAttribute('stroke', 'currentColor');
    expect(icon?.querySelector('image')).toBeNull();
    return icon?.innerHTML;
  });
  expect(new Set(drawn).size).toBe(PROVIDERS.length);
});
