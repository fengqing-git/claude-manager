import { beforeAll, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { mergeNote } from './mergeNote';

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

const left = (files: string) =>
  `new files that look like secrets were not committed (${files}); they are in its worktree, which stays`;

it.each([
  [left('.env'), '看起來像機密的檔案沒有提交，留在原處：.env'],
  [
    left('.env, a.pem and 12 more'),
    '看起來像機密的檔案沒有提交，留在原處：.env、a.pem，還有 12 個',
  ],
  [
    'it had changes that were not committed: they are committed on cm/a-t00001, which stays',
    '沒提交的修改已提交到分支 cm/a-t00001，分支留著',
  ],
  [
    'cm/a-t00001 has commits that were not merged; it stays',
    '分支 cm/a-t00001 還有沒合併的提交，留著',
  ],
  ['a message came for it meanwhile: it goes on with that', '途中來了新訊息，任務接著做'],
  ['git said something new', 'git said something new'],
])('says in the person’s language what came with a merge', (reason, words) => {
  expect(mergeNote(reason, t)).toBe(words);
});
