import lines from '@newsLines';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { type NewsSaid, namedCount, newsLines } from './newsLines';
import { newsSentences } from './newsWords';

const told = (...entries: string[]) => `${lines.head}\n${entries.join('\n\n')}\n`;
const clock = (at: string) => `[${at}]`;
const named = (name: string) => lines.entries.find((entry) => entry.name === name);

describe('news the daemon typed in', () => {
  it.each(lines.entries)('read back as the daemon says them: $name', (entry) => {
    const read = newsLines(told(entry.text));
    expect(read?.more).toBe(0);
    expect(read?.entries).toHaveLength(1);
    const [only] = read?.entries ?? [];
    expect(only?.said).toEqual(entry.said);
    expect(only?.parts).toEqual(entry.parts);
  });

  it('read back news from before the pilot was renamed', () => {
    const moved = named('moved_in');
    const earlier = (moved?.text ?? '').replace('The pilot of goal', 'The lead of goal');
    expect(earlier).toMatch(/^The lead of goal/);
    expect(newsLines(told(earlier))?.entries[0]?.said).toEqual(moved?.said);
  });

  it('come apart where a blank line stands outside members’ words, with how many more come', () => {
    const [question, done, stopped] = ['question', 'done', 'stopped'].map(named);
    const more = lines.more.replace('{count}', '3');
    const read = newsLines(
      `${told(question?.text ?? '', done?.text ?? '', stopped?.text ?? '')}\n${more}\n`,
    );
    expect(read?.entries.map((entry) => entry.said?.kind)).toEqual(['question', 'done', 'stopped']);
    expect(read?.more).toBe(3);
    const blank = '<data 0123456789ab>\nOne.\n\nTwo.\n</data 0123456789ab>';
    const spaced = (stopped?.text ?? '').replace(/<data[\s\S]*?<\/data 0123456789ab>/, blank);
    expect(newsLines(told(spaced))?.entries[0]?.parts).toEqual([
      { label: 'detail', text: 'One.\n\nTwo.' },
    ]);
    expect(newsLines(told(question?.text ?? '').replace(/\n/g, '\r\n'))?.entries[0]?.said).toEqual(
      question?.said,
    );
  });

  it('keep what they do not know as it came, without what is for Claude', () => {
    const read = newsLines(told('Something new happened to “登入頁” (t00001).\nNext: read it.'));
    expect(read?.entries[0]).toEqual({
      said: null,
      parts: [],
      original: 'Something new happened to “登入頁”.',
    });
    const odd = 'The person paused all work: nothing starts, merges or lands until it is resumed.';
    expect(newsLines(told(`${odd}\nA line of a newer daemon.`))?.entries[0]?.parts).toEqual([
      { label: null, text: 'A line of a newer daemon.' },
    ]);
  });

  it('keep a kind whose words changed as it came, with its new lines', () => {
    const approval = named('approval_summary')?.text ?? '';
    const changed = approval.replace('Its summary, as the person reads it first:', 'Its gist:');
    expect(newsLines(told(changed))?.entries[0]?.parts.at(-2)).toEqual({
      label: null,
      text: 'Its gist:',
    });
    const room = (named('quota_runs_out')?.text ?? '').replace('Cards with room', 'Seats free');
    const read = newsLines(told(room))?.entries[0];
    expect(read?.said).toMatchObject({ kind: 'quotaRunsOut' });
    expect(read?.said).not.toHaveProperty('room');
    expect(read?.parts).toEqual([{ label: null, text: 'Seats free now: 審查, 後端.' }]);
    const window = (named('quota_runs_out')?.text ?? '').replace(
      'its weekly usage',
      'its monthly usage',
    );
    expect(newsLines(told(window))?.entries[0]?.said).toBeNull();
  });

  it('are only what the daemon typed in', () => {
    expect(newsLines('[Collaboration update]\n\nTask t7k2a "x" — Demo1 finished.')).toBeNull();
    expect(newsLines('please read the [Crew update]\n')).toBeNull();
  });

  it('count the tasks a list names', () => {
    expect(namedCount('t00001')).toBe(1);
    expect(namedCount('t00001, t00002')).toBe(2);
    expect(namedCount('t00001, t00002 and 38 more')).toBe(40);
  });
});

describe('news in the person’s language', () => {
  const t = i18n.getFixedT('zh-TW');
  const said = (name: string) => named(name)?.said as NewsSaid;

  it.each([
    ['question', ['前端對「登入頁」有個問題']],
    ['approval', ['前端為「登入頁」請求執行指令']],
    ['approval_summary', ['前端為「登入頁」請求執行指令']],
    ['done', ['後端回報「註冊頁」完成了', '第 1 版，共 2 版']],
    ['done_review', ['前端回報「部署」完成，但還沒驗證', '審查結論：修了再放行，2 則意見']],
    ['done_failed', ['前端回報「部署」做不到']],
    ['stopped', ['後端在「API 限流」停下了：同樣的錯誤連續出現三次']],
    ['stopped_other', ['後端在「API 限流」停下了：被停下了']],
    ['stopped_by_plugin', ['後端在「API 限流」停下了：插件「Tidy」停下了它']],
    ['stuck_discarded', ['「發版」在等的 2 個任務已被捨棄']],
    [
      'resting',
      [
        'Work（前端、後端）已達用量上限，[2026-12-06T13:26:00Z] 重置',
        '它在這裡的 2 個任務會等著，之後自動接續',
      ],
    ],
    [
      'unavailable',
      ['Work（前端、後端）目前無法工作，已通知你', '它在這裡的 2 個任務會等著，之後自動接續'],
    ],
    [
      'resting_family',
      [
        'Work 的 Claude/GPT 模型（前端、後端）已達用量上限，[2026-12-06T13:26:00Z] 重置',
        '它在這裡的 2 個任務會等著，之後自動接續',
      ],
    ],
    [
      'resting_family_others',
      [
        'Work 的 Claude/GPT 模型（前端、後端）已達用量上限，[2026-12-06T13:26:00Z] 重置',
        '它在其他模型上的卡片照常工作：審查',
        '它在這裡的 2 個任務會等著，之後自動接續',
      ],
    ],
    ['lineup_applied', ['你套用了陣容：前端、後端']],
    ['moved_in', ['目標「舊目標」的駕駛員把 2 個任務移到這個目標，現在歸這裡負責']],
    ['job_exited', ['背景工作結束了，結束碼 1']],
    ['hand_in_merged', ['專案佇列已合併「登入頁」，提交 abc1234']],
    ['silent', ['前端在「登入頁」已經 20 分鐘沒有動靜']],
    [
      'quota_held',
      [
        'Work（前端）的 5 小時額度已用了 95%，[2026-12-06T18:43:00Z] 重置',
        '新任務會等它重置後再開始',
      ],
    ],
    ['quota_weekly', ['Work（前端）的每週額度已用了 80%', '新任務仍會在它上面開始']],
    [
      'quota_runs_out',
      [
        '照目前的速度，Work（前端）的每週額度約在 [2026-12-06T16:00:00Z] 用完，比 [2026-12-07T08:43:00Z] 的重置還早',
        '現在還有餘力的卡片：審查、後端',
      ],
    ],
    [
      'quota_runs_out_named',
      [
        '照目前的速度，Antigravity (Claude/GPT)（前端）的 Claude/GPT 5 小時額度約在 [2026-12-06T16:00:00Z] 用完',
        '現在沒有卡片還有餘力',
      ],
    ],
    ['chats_busy', ['協作用的對話都在使用中，3 個任務排隊等候']],
    ['paused', ['你暫停了所有工作']],
    ['paused_by_plugin', ['插件「Tidy」暫停了所有工作']],
    ['resumed_by_plugin', ['插件「Tidy」恢復了所有工作']],
    ['watch_cancelled_by_plugin', ['插件「Tidy」取消了駕駛員在等的事']],
    ['disks_low', ['工作會用到的磁碟快滿了（剩不到 20 GB，也不到一成），還沒有工作因此停下']],
  ])('%s', (name, sentences) => {
    expect(newsSentences(said(name), t, clock)).toEqual(sentences);
  });

  it('sets a Latin name apart and steps a title’s own quotes down', () => {
    const asked: NewsSaid = { kind: 'question', member: 'Codex', title: '改「登入」頁' };
    expect(newsSentences(asked, t, clock)).toEqual(['Codex 對「改『登入』頁」有個問題']);
  });

  it('names a plugin for what it did, never the person', () => {
    const paused: NewsSaid = { kind: 'pausedByPlugin', plugin: '「整理」小幫手' };
    expect(newsSentences(paused, t, clock)).toEqual(['插件「『整理』小幫手」暫停了所有工作']);
    for (const name of ['stopped_by_plugin', 'paused_by_plugin', 'watch_cancelled_by_plugin']) {
      for (const sentence of newsSentences(said(name), t, clock)) {
        expect(sentence, name).not.toMatch(/你/);
      }
    }
    const english = i18n.getFixedT('en');
    expect(newsSentences(said('stopped_by_plugin'), english, clock)).toEqual([
      '後端 stopped on “API 限流”: plugin “Tidy” stopped it',
    ]);
  });

  it('has a sentence for every kind the daemon says', () => {
    for (const language of ['en', 'zh-TW', 'zh-CN', 'ja']) {
      const each = i18n.getFixedT(language);
      for (const entry of lines.entries) {
        for (const sentence of newsSentences(entry.said as NewsSaid, each, clock)) {
          expect(sentence, `${language} ${entry.name}`).not.toMatch(/crew\.news|\{|^$/);
        }
      }
    }
  });
});
