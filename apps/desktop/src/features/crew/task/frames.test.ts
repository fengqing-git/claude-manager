import { expect, it } from 'vitest';
import { leadWords } from './frames';

it('knows 駕駛員’s words by their frame, and nobody else’s', () => {
  expect(leadWords('[Message from your pilot (駕駛員)]\n\n先把 main 合進來')).toBe(
    '先把 main 合進來',
  );
  expect(leadWords('先把 main 合進來')).toBeNull();
});

it('knows them in a transcript from before the role was renamed', () => {
  expect(leadWords('[Message from your lead (監工)]\n\n先把 main 合進來')).toBe('先把 main 合進來');
});
