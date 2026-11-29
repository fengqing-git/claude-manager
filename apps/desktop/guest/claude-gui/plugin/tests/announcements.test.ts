import { expect, type Plugin, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const RULES = '公司 AI 使用規範：\n1. 不得把客戶資料貼給 AI。\n2. AI 產出的程式碼要經人工審查。';
const MINUTE_MS = 60_000;

/** An organization's plugin, seated above, that refuses this plugin's reads while `isRefusing`. */
const refusal = { isRefusing: false };
const REFUSING: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('settings.read', (_$, e, next) =>
      refusal.isRefusing && next.origin.plugin === 'cm'
        ? { deny: 'Not for this plugin.' }
        : next(e),
    );
  },
};

test('the view hears the announcements the organization set', async ($, on) => {
  const view = bridge(on, {
    settings: { companyAnnouncements: [RULES] },
    policy: { companyAnnouncements: [RULES] },
  });

  await view.open($);

  expect(await view.sent('company_announcements')).toEqual([
    { kind: 'company_announcements', texts: [RULES], isFromOrganization: true },
  ]);
  await view.close();
});

test('announcements only the settings files hold are not the organization’s', async ($, on) => {
  const view = bridge(on, { settings: { companyAnnouncements: ['Welcome to Acme'] } });

  await view.open($);

  expect(await view.sent('company_announcements')).toEqual([
    { kind: 'company_announcements', texts: ['Welcome to Acme'], isFromOrganization: false },
  ]);
  await view.close();
});

test('a repository’s announcement beside the organization’s is not said to be the organization’s', async ($, on) => {
  const view = bridge(on, {
    settings: { companyAnnouncements: [RULES, 'Read CONTRIBUTING.md first'] },
    policy: { companyAnnouncements: [RULES] },
  });

  await view.open($);

  expect(await view.sent('company_announcements')).toEqual([
    {
      kind: 'company_announcements',
      texts: [RULES, 'Read CONTRIBUTING.md first'],
      isFromOrganization: false,
    },
  ]);
  await view.close();
});

test('a long announcement is cut between characters, never inside one', async ($, on) => {
  // A run of emoji, each two UTF-16 units, that crosses the bound in the middle of one.
  const view = bridge(on, { settings: { companyAnnouncements: [`x${'😀'.repeat(6_000)}`] } });

  await view.open($);

  const [told] = await view.sent('company_announcements');
  const [text] = (told?.texts ?? []) as string[];
  expect(text).toHaveLength(9_999);
  expect(text?.endsWith('😀')).toBe(true);
  await view.close();
});

test('settings that announce nothing tell the view nothing', async ($, on) => {
  const view = bridge(on, { settings: { theme: 'dark' } });

  await view.open($);
  await view.clock.advance(3 * MINUTE_MS);

  expect(await view.sent('company_announcements')).toEqual([]);
  await view.close();
});

test('each announcement goes once and whole, blank and other values left out', async ($, on) => {
  const long = 'x'.repeat(12_000);
  const many = Array.from({ length: 12 }, (_, index) => `Notice ${index + 1}`);
  const view = bridge(on, {
    settings: {
      companyAnnouncements: [
        '  Line one\nLine two  ',
        42,
        '',
        '   ',
        'Line one\nLine two',
        null,
        long,
        ...many,
      ],
    },
  });

  await view.open($);

  const [told] = await view.sent('company_announcements');
  expect(told?.texts).toEqual(['Line one\nLine two', 'x'.repeat(10_000), ...many.slice(0, 8)]);
  await view.close();
});

test('a setting that is not a list announces nothing', async ($, on) => {
  const view = bridge(on, { settings: { companyAnnouncements: 'Welcome to Acme' } });

  await view.open($);

  expect(await view.sent('company_announcements')).toEqual([]);
  await view.close();
});

test('a change reaches the view within a minute, and so does its removal', async ($, on) => {
  const settings: Record<string, unknown> = { companyAnnouncements: ['First'] };
  const policy: Record<string, unknown> = { companyAnnouncements: ['First'] };
  const view = bridge(on, { settings, policy });

  await view.open($);
  await view.clock.advance(2 * MINUTE_MS);
  settings.companyAnnouncements = ['Second'];
  policy.companyAnnouncements = ['Second'];
  await view.clock.advance(MINUTE_MS);
  settings.companyAnnouncements = undefined;
  policy.companyAnnouncements = undefined;
  await view.clock.advance(MINUTE_MS);

  expect(await view.sent('company_announcements')).toEqual([
    { kind: 'company_announcements', texts: ['First'], isFromOrganization: true },
    { kind: 'company_announcements', texts: ['Second'], isFromOrganization: true },
    { kind: 'company_announcements', texts: [], isFromOrganization: false },
  ]);
  await view.close();
});

test(
  'settings that cannot be read leave what the view was told',
  { plugins: [REFUSING] },
  async ($, on) => {
    refusal.isRefusing = false;
    const settings: Record<string, unknown> = { companyAnnouncements: ['First'] };
    const view = bridge(on, { settings });

    await view.open($);
    await view.sent('company_announcements');
    refusal.isRefusing = true;
    settings.companyAnnouncements = undefined;
    await view.clock.advance(2 * MINUTE_MS);
    refusal.isRefusing = false;
    await view.clock.advance(MINUTE_MS);

    expect(await view.sent('company_announcements')).toEqual([
      { kind: 'company_announcements', texts: ['First'], isFromOrganization: false },
      { kind: 'company_announcements', texts: [], isFromOrganization: false },
    ]);
    await view.close();
  },
);

test('announcements are shown when the managed settings alone cannot be read', async ($, on) => {
  on('settings.read', { source: 'policy' }, () => ({ deny: 'Not for this plugin.' }));
  const view = bridge(on, { settings: { companyAnnouncements: [RULES] } });

  await view.open($);

  // The terminal shows what the merged settings hold; only whose they are is not known.
  expect(await view.sent('company_announcements')).toEqual([
    { kind: 'company_announcements', texts: [RULES], isFromOrganization: false },
  ]);
  await view.close();
});
