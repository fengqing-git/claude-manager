import { describe, expect, it, vi } from 'vitest';
import type { ErrorCode } from '@/ipc/types';
import { describeError } from './errorText';

const platform = vi.hoisted(() => ({ windows: false }));
vi.mock('@/lib/platform', () => ({ isWindows: () => platform.windows }));

describe.each([false, true])('terminal image errors on Windows=%s', (windows) => {
  it('explains the tab limit in both languages without exposing daemon details', () => {
    platform.windows = windows;
    const error = {
      code: 'invalid_request' as const,
      message: 'private guest details must stay hidden',
      params: { reason: 'terminal_image_limit' },
    };
    expect(describeError(error, 'zh-TW')).toEqual({
      title: '這段對話已達圖片上限',
      hint: '請開一個新對話接續這段對話，再貼上圖片。',
    });
    expect(describeError(error, 'en')).toEqual({
      title: 'This conversation has reached its image limit',
      hint: 'Open a new conversation and resume this one to paste more images.',
    });
  });

  it('distinguishes an ended terminal from malformed image data', () => {
    platform.windows = windows;
    const error = {
      code: 'cancelled' as const,
      message: 'private guest details must stay hidden',
      params: { reason: 'terminal_image_ended' },
    };
    expect(describeError(error, 'zh-TW').title).toBe('這段對話的終端機已結束');
    expect(describeError(error, 'en').hint).toBe(
      'Open a new conversation before pasting the image.',
    );
  });

  it('ignores unknown reasons and mismatched error codes', () => {
    platform.windows = windows;
    const error = { code: 'invalid_request' as const, message: 'hidden' };
    expect(describeError({ ...error, params: { reason: 'unknown-private-reason' } }, 'en')).toEqual(
      describeError(error, 'en'),
    );
    expect(describeError({ ...error, params: { reason: 'terminal_image_ended' } }, 'en')).toEqual(
      describeError(error, 'en'),
    );
  });
});

describe('requests refused while the background service runs on another computer', () => {
  it('say so, and where to go instead, rather than calling the request invalid', () => {
    const error = {
      code: 'invalid_request' as const,
      message: 'system.shutdown is left to the app on the computer the background service runs on',
      params: { reason: 'remote_daemon' },
    };
    expect(describeError(error, 'zh-CN')).toEqual({
      title: '连着另一台电脑时不能这样做',
      hint: '后台服务在另一台电脑上运行。请在那台电脑的 Claude Manager 里操作。',
    });
    expect(describeError(error, 'en').title).toBe(
      'Not available while connected to another computer',
    );
    expect(describeError({ ...error, code: 'busy' }, 'en')).toEqual(
      describeError({ code: 'busy', message: 'hidden' }, 'en'),
    );
  });
});

describe('download errors', () => {
  it('names the base image the daemon calls Linux as the sandbox base image', () => {
    platform.windows = false;
    const failed = {
      code: 'download_failed' as const,
      message: 'refused',
      params: { component: 'Linux' },
    };
    expect(describeError(failed, 'zh-TW').title).toBe('無法下載沙箱基底映像');
    expect(describeError(failed, 'en').title).toBe("Couldn't download the sandbox base image");
    expect(describeError({ ...failed, code: 'component_missing' }, 'ja').title).toBe(
      '必要なダウンロード項目がありません：サンドボックスのベースイメージ',
    );
    expect(describeError({ ...failed, params: { component: 'report.pdf' } }, 'zh-TW').title).toBe(
      '無法下載 report.pdf',
    );
  });
});

describe.each([false, true])('phone remote errors on Windows=%s', (windows) => {
  it('names the phone pairings, not proxy passwords, when the keychain fails them', () => {
    platform.windows = windows;
    const error = {
      code: 'keychain_failed' as const,
      message: 'the keychain could not keep the phone pairings',
      params: { reason: 'phone_pairings' },
    };
    const text = describeError(error, 'zh-TW');
    expect(text.title).toBe('無法讀取或儲存手機的配對');
    expect(text.hint).toBe(
      describeError({ code: 'keychain_failed', message: 'proxy' }, 'zh-TW').hint,
    );
    expect(describeError(error, 'en').title).toBe('Can’t read or save the phone pairings');
  });

  it('says how many phones a computer takes', () => {
    platform.windows = windows;
    const error = {
      code: 'phone_limit_reached' as const,
      message: 'this computer has as many phones as it may',
      params: { limit: '5' },
    };
    expect(describeError(error, 'zh-TW')).toEqual({
      title: '這台電腦的手機已達上限',
      hint: '每台電腦最多配對 5 支手機。請先在「設定 › 手機」移除一支，再加入新的。',
    });
  });
});

describe.each([false, true])('the limit of running conversations on Windows=%s', (windows) => {
  it('says how many may run, that ended ones do not count, and what makes room', () => {
    platform.windows = windows;
    const error = {
      code: 'chat_limit_reached' as const,
      message: 'at most 32 chats can run at once',
      params: { limit: '32' },
    };
    expect(describeError(error, 'zh-CN')).toEqual({
      title: '同时进行的对话已达上限',
      hint: '最多同时进行 32 个对话，已经结束的不算在内。请关掉几个不再需要、还在进行的对话的标签页，然后重试。',
    });
    expect(describeError(error, 'en').hint).toBe(
      "Up to 32 conversations can run at once; ended ones don't count. Close the tabs of a few running conversations you no longer need, then try again.",
    );
  });
});

describe('Linux helper account errors', () => {
  const blocked = (reason: string) => ({
    code: 'vm_start_failed' as const,
    message: 'the VM failed to start: runtime service rejected S-1-5-21-1-2-3-1001',
    params: { account: 'Work', detail: 'private detail', reason },
  });

  it('say on Windows what company policy blocked and what IT has to allow', () => {
    platform.windows = true;
    const account = describeError(blocked('windows_helper_account'), 'en');
    expect(account.title).toBe('Company policy blocked the sandbox’s helper account');
    expect(account.hint).toContain('Deny log on locally');
    expect(account.hint).toContain('Log on as a batch job');
    expect(describeError(blocked('windows_helper_logon'), 'zh-TW').hint).toContain(
      '「拒絕以批次工作登入」',
    );
    expect(describeError(blocked('windows_helper_logon'), 'en').hint).not.toContain(
      'Access this computer from the network',
    );
    expect(describeError(blocked('windows_helper_logon'), 'zh-CN').title).toBe(
      '公司策略不允许沙箱的辅助账号登录',
    );
    expect(describeError(blocked('windows_helper_conflict'), 'en').hint).toContain('cmlinux-');
    for (const reason of [
      'windows_helper_account',
      'windows_helper_logon',
      'windows_helper_conflict',
    ]) {
      for (const language of ['en', 'zh-TW', 'zh-CN', 'ja'] as const) {
        const text = describeError(blocked(reason), language);
        expect(`${text.title} ${text.hint}`).not.toMatch(/S-1-5|private/);
      }
    }
  });

  it('fall back to the general start failure elsewhere and for unknown reasons', () => {
    const { reason: _, ...params } = blocked('').params;
    const plain = { ...blocked(''), params };
    for (const windows of [false, true]) {
      platform.windows = windows;
      const general = describeError(plain, 'en');
      expect(general.title).toContain('“Work”');
      expect(describeError(blocked('helper_private_reason'), 'en')).toEqual(general);
    }
    platform.windows = false;
    expect(describeError(blocked('windows_helper_logon'), 'en')).toEqual(
      describeError(plain, 'en'),
    );
  });
});

describe('a stopped Windows runtime service', () => {
  const stopped = {
    code: 'vm_start_failed' as const,
    message: 'the runtime service is not running: starting it failed: Access is denied.',
    params: {
      account: 'Work',
      detail: 'private detail',
      reason: 'windows_runtime_service_stopped',
    },
  };

  it('says on Windows to try again later, then restart the PC, in every language', () => {
    platform.windows = true;
    expect(describeError(stopped, 'zh-CN')).toEqual({
      title: 'Claude Manager 的运行环境服务没有在运行',
      hint: '请过一会儿再试一次；还是不行，再重启这台电脑。重启后仍然不行，请重新安装 Claude Manager。',
    });
    expect(describeError(stopped, 'en').hint).toMatch(
      /^Wait a moment and try again\..*restart this PC/,
    );
    for (const language of ['en', 'zh-TW', 'zh-CN', 'ja'] as const) {
      const text = describeError(stopped, language);
      expect(text.hint).toContain('Claude Manager');
      expect(`${text.title} ${text.hint}`).not.toMatch(/private|Access is denied|errorReason/);
    }
  });

  it('falls back to the general start failure on the Mac', () => {
    platform.windows = false;
    const { reason: _, ...params } = stopped.params;
    expect(describeError(stopped, 'en')).toEqual(describeError({ ...stopped, params }, 'en'));
  });
});

describe('drives that Windows hides from Claude Manager', () => {
  const folder = {
    code: 'disk_location_unusable' as const,
    message: 'private detail',
    params: { path: 'D:\\', reason: 'drives_hidden' },
  };
  const start = {
    code: 'vm_start_failed' as const,
    message: 'the VM failed to start: runtime service rejected Linux disk drive lookup',
    params: { account: 'Work', detail: 'private detail', reason: 'windows_drives_hidden' },
  };
  const places = {
    en: ['the Start menu', 'Settings › About and diagnostics'],
    'zh-TW': ['「開始」功能表', '「設定 › 關於與診斷」'],
    'zh-CN': ['“开始”菜单', '“设置 › 关于与诊断”'],
    ja: ['「スタート」メニュー', '「設定 › 情報と診断」'],
  };

  it('send people to the Start menu and the background service, in every language', () => {
    platform.windows = true;
    for (const language of ['en', 'zh-TW', 'zh-CN', 'ja'] as const) {
      for (const error of [folder, start]) {
        const text = describeError(error, language);
        for (const place of places[language]) expect(text.hint).toContain(place);
        expect(`${text.title} ${text.hint}`).not.toContain('private');
      }
    }
    expect(describeError(folder, 'zh-CN').title).toBe('“D:\\”放不了沙箱');
    expect(describeError(start, 'zh-CN')).toEqual({
      title: 'Windows 不让 Claude Manager 查看这台电脑的磁盘',
      hint: '多半是因为 Claude Manager 由别的程序打开，数据都还在。请先退出，从“开始”菜单重新打开，到“设置 › 关于与诊断”重启后台服务，然后再次启动账号。',
    });
    expect(describeError(start, 'en').hint).toMatch(/then start the account again\.$/);
  });

  it('fall back to the general start failure on the Mac', () => {
    platform.windows = false;
    const { reason: _, ...params } = start.params;
    expect(describeError(start, 'en')).toEqual(describeError({ ...start, params }, 'en'));
  });
});

describe.each([false, true])('a damaged sandbox disk on Windows=%s', (windows) => {
  const damaged = {
    code: 'account_archive_unsupported' as const,
    message: 'private details',
    params: { reason: 'linux_disk_damaged' },
  };

  it('says how to repair it and where to report it, not that the copy is unsupported', () => {
    platform.windows = windows;
    const text = describeError(damaged, 'zh-TW');
    expect(text.title).toBe('這個帳號的沙箱磁碟有錯誤');
    expect(text.hint).toContain('請先啟動帳號並等它啟動完成');
    expect(text.hint).toContain('「設定 › 關於與診斷」的「回饋問題或建議」');
    const english = describeError(damaged, 'en');
    expect(english.title).toBe('This account’s sandbox disk has errors');
    expect(english.hint).toContain('Settings › About and diagnostics');
    expect(english.hint).not.toContain('private details');
    expect(describeError(damaged, 'zh-CN').hint).toContain('“设置 › 关于与诊断”');
    expect(describeError(damaged, 'ja').hint).toContain('「設定 › 情報と診断」');
  });

  it('leaves other reasons to the general text', () => {
    platform.windows = windows;
    const general = describeError({ ...damaged, params: {} }, 'en');
    expect(general.title).toBe('This account cannot be transferred here');
    expect(describeError({ ...damaged, code: 'backup_corrupt' }, 'en').title).not.toBe(
      'This account’s sandbox disk has errors',
    );
  });
});

describe('shared folder errors', () => {
  const denied = (reason?: string) => ({
    code: 'folder_access_denied' as const,
    message: 'access to /Volumes/MantouSSD/app was denied (EPERM)',
    params: { path: '/Volumes/MantouSSD/app', ...(reason ? { reason } : {}) },
  });

  it('tells macOS refusing the background service from missing permissions', () => {
    platform.windows = false;
    const refused = describeError(denied('refused'), 'zh-TW');
    expect(refused.title).toBe(
      'macOS 拒絕讓 Claude Manager 的背景服務存取「/Volumes/MantouSSD/app」',
    );
    expect(refused.hint).toContain('資安軟體');
    const locked = describeError(denied('no_permission'), 'en');
    expect(locked.title).toBe('Your user account has no permission for “/Volumes/MantouSSD/app”');
    expect(locked.hint).not.toContain('Privacy');
  });

  it('never points only at the privacy settings when the cause is unknown', () => {
    platform.windows = false;
    const text = describeError(denied(), 'en');
    expect(text.hint).toContain('security software');
    expect(text.hint).toContain('Finder');
  });

  it('says a disk is not connected', () => {
    platform.windows = false;
    const gone = {
      code: 'folder_missing' as const,
      message: 'gone',
      params: { path: '/Volumes/MantouSSD/app', reason: 'disk_missing' },
    };
    expect(describeError(gone, 'ja').title).toBe(
      '「/Volumes/MantouSSD/app」があるディスクが接続されていません',
    );
  });

  it('keeps the Windows texts on Windows', () => {
    platform.windows = true;
    expect(describeError(denied('no_permission'), 'en').hint).toContain('Windows');
    platform.windows = false;
  });
});

describe('proxies refused for one of their settings', () => {
  const refused = (params?: Record<string, string>) => ({
    code: 'proxy_link_invalid' as const,
    message: 'the proxy configuration is not allowed',
    ...(params && { params }),
  });

  it('name the setting to remove', () => {
    const error = refused({ reason: 'forbidden_setting', setting: 'domainStrategy' });
    expect(describeError(error, 'zh-CN')).toEqual({
      title: '无法使用这个代理链接',
      hint: '其中的“domainStrategy”设置不能用：它会影响这台电脑，或不经过代理节点联网。请删掉它，再重新粘贴。',
    });
    for (const language of ['en', 'zh-TW', 'ja'] as const) {
      const text = describeError(error, language);
      expect(text.title).toBe(describeError(refused(), language).title);
      expect(text.hint).toContain('domainStrategy');
    }
  });

  it('say what to look for when a value or a mask is refused, not the setting', () => {
    const environment = refused({ reason: 'environment_value', setting: 'address' });
    expect(describeError(environment, 'zh-CN')).toEqual({
      title: '无法使用这个代理链接',
      hint: '“address”的值用了“env:”，会读取这台电脑的环境变量，不能这样写。请改成实际的值，再重新粘贴。',
    });
    const mask = refused({ reason: 'forbidden_mask', setting: 'realm' });
    expect(describeError(mask, 'zh-CN')).toEqual({
      title: '无法使用这个代理链接',
      hint: 'finalmask（链接里写作 fm）里类型为“realm”的混淆不能用：它会影响这台电脑，或不经过代理节点联网。请删掉它，再重新粘贴。',
    });
    for (const language of ['en', 'zh-TW', 'ja'] as const) {
      expect(describeError(environment, language).hint).toMatch(/address.*env:/);
      const { hint } = describeError(mask, language);
      for (const word of ['finalmask', 'fm', 'realm']) expect(hint).toContain(word);
    }
  });

  it('name a saved proxy, whatever it is refused for', () => {
    const saved = { proxy: 'Tokyo' };
    for (const language of ['en', 'zh-CN', 'zh-TW', 'ja'] as const) {
      const text = describeError(refused(saved), language);
      expect(text.title).toContain('Tokyo');
      expect(text.hint).toBe(describeError(refused(), language).hint);
      const repeated = describeError(refused({ ...saved, reason: 'repeated_setting' }), language);
      expect(repeated.title).toBe(text.title);
    }
  });

  it('say that one setting is there twice', () => {
    for (const language of ['en', 'zh-CN', 'zh-TW', 'ja'] as const) {
      const { hint } = describeError(refused({ reason: 'repeated_setting' }), language);
      expect(hint).toContain('Address');
    }
  });

  // What each hint has to name, in any language.
  it.each([
    ['skips_verification', /allowInsecure.*pinnedPeerCertSha256.*pcs/],
    ['front_missing', /dialerProxy.*tag.*outbounds.*tag/],
    ['same_tag', /tag.*dialerProxy/],
    ['front_loop', /dialerProxy/],
    ['several_proxies', /dialerProxy.*direct.*block/],
    ['credentials', /255.*user.*pass.*servers.*address/],
    ['one_server', /SOCKS5/],
    ['front_unclear', /front node|前置节点|前置節點|前段ノード/],
  ])('say what is wrong with the nodes of a proxy: %s', (reason, named) => {
    for (const language of ['en', 'zh-CN', 'zh-TW', 'ja'] as const) {
      const general = describeError(refused(), language);
      const text = describeError(refused({ reason }), language);
      expect(text.title).toBe(general.title);
      expect(text.hint).toMatch(named);
      expect(text.hint).not.toBe(general.hint);

      const saved = describeError(refused({ reason, proxy: 'Tokyo' }), language);
      expect(saved.title).toBe(describeError(refused({ proxy: 'Tokyo' }), language).title);
      expect(saved.hint).toBe(text.hint);
    }
  });

  it('say why a saved proxy does not connect when its front node is unclear', () => {
    const error = refused({ reason: 'front_unclear', proxy: 'Tokyo' });
    expect(describeError(error, 'zh-CN')).toEqual({
      title: '代理服务器“Tokyo”无法使用',
      hint: '它的记录和保存的设置对不上，不确定要不要先经过前置节点，所以没有连接，以免绕过前置节点直接连出去。请重新粘贴完整的设置（连同前置节点），或删除后重新添加。',
    });
    expect(describeError(error, 'en').hint).toContain('could bypass that node');
  });

  it('keep the general text for any other problem', () => {
    const general = describeError(refused(), 'en');
    expect(general.hint).toContain('VLESS');
    for (const reason of ['forbidden_setting', 'environment_value', 'forbidden_mask']) {
      expect(describeError(refused({ reason }), 'en')).toEqual(general);
    }
    for (const reason of ['something-new', 'constructor']) {
      expect(describeError(refused({ reason, setting: 'address' }), 'en')).toEqual(general);
    }
  });
});

describe('proxies that go through another one first', () => {
  const LANGUAGES = ['en', 'zh-CN', 'zh-TW', 'ja'] as const;
  const failed = (code: ErrorCode, params?: Record<string, string>) => ({
    code,
    message: 'private details',
    ...(params && { params }),
  });
  const refused = (reason: string, params: Record<string, string> = { proxy: 'Static IP' }) =>
    failed('proxy_front_invalid', { reason, ...params });

  it('name the one on the way that fails, and the one it leads to', () => {
    const front = failed('proxy_front_unreachable', { proxy: 'Static IP', front: 'Tokyo 1' });
    expect(describeError(front, 'zh-CN')).toEqual({
      title: '前置代理“Tokyo 1”连不上',
      hint: '“Static IP”要先经过它才能连接。请先检查“Tokyo 1”。',
    });
    const exit = failed('proxy_exit_unreachable', { proxy: 'Static IP', front: 'Tokyo 1' });
    expect(describeError(exit, 'zh-CN').title).toBe('“Tokyo 1”正常，但“Static IP”没有回应');
    for (const language of LANGUAGES) {
      for (const error of [front, exit]) {
        const { title, hint } = describeError(error, language);
        expect(title).toContain('Tokyo 1');
        expect(`${title} ${hint}`).toContain('Static IP');
      }
    }
  });

  it('speak of its own front node when what fails has no name', () => {
    const front = failed('proxy_front_unreachable', { proxy: 'Static IP' });
    expect(describeError(front, 'zh-CN')).toEqual({
      title: '“Static IP”自带的前置节点连不上',
      hint: '请检查粘贴的内容里前置节点的设置，或向服务商确认它可以使用。',
    });
    const exit = failed('proxy_exit_unreachable', { proxy: 'Static IP' });
    expect(describeError(exit, 'zh-CN')).toEqual({
      title: '自带的前置节点正常，但“Static IP”没有回应',
      hint: '请检查“Static IP”的地址和端口。有些服务商只接受特定地区的连接，可以换一个前置节点再试。',
    });
    for (const language of LANGUAGES) {
      for (const error of [front, exit]) {
        const { title, hint } = describeError(error, language);
        expect(title).toContain('Static IP');
        expect(`${title} ${hint}`).not.toMatch(/[{}]|private/);
      }
    }
  });

  it.each([
    ['loop', null, '所选的代理自己也要经过它，会绕成一圈，连不出去。请换一个，或选择直接连接。'],
    ['too_many', '4', '“Static IP”前面最多经过 4 个代理，这样就超过了。请换一个，或选择直接连接。'],
    [
      'servers',
      '8',
      '“Static IP”的整条路线最多经过 8 台服务器，这样就超过了。请换一个，或选择直接连接。',
    ],
    ['udp', null, '走 UDP 的代理不能先经过别的代理。请选择直接连接。'],
  ])('say why one can’t be gone through: %s', (reason, limit, hint) => {
    const error = refused(reason, { proxy: 'Static IP', ...(limit ? { limit } : {}) });
    expect(describeError(error, 'zh-CN')).toEqual({
      title: '“Static IP”不能先经过这个代理',
      hint,
    });
    for (const language of LANGUAGES) {
      const general = describeError(refused('something-new'), language);
      const text = describeError(error, language);
      expect(text.title).toBe(general.title);
      expect(text.hint).not.toBe(general.hint);
      expect(text.hint).toContain(limit ?? '');
      expect(text.hint).not.toMatch(/[{}]/);
    }
  });

  it('say that a proxy and those before it do not fit in an exported file', () => {
    expect(describeError(refused('export_size'), 'zh-CN')).toEqual({
      title: '无法导出“Static IP”和它先经过的代理',
      hint: '合在一起太大，放不进导出的文件。请先让账号改用别的代理，或让“Static IP”直接连接，再导出。',
    });
    for (const language of LANGUAGES) {
      const { title, hint } = describeError(refused('export_size'), language);
      expect(title).toContain('Static IP');
      expect(hint).toContain('Static IP');
    }
  });

  it('keep the general text for a reason without its numbers, or without a name', () => {
    for (const language of LANGUAGES) {
      const general = describeError(refused('something-new'), language);
      expect(describeError(refused('too_many'), language)).toEqual(general);
      const nameless = describeError(refused('something-new', {}), language);
      expect(nameless.hint).toBe(general.hint);
      expect(nameless.title).not.toMatch(/[{}]/);
    }
  });

  it('name the proxies that still go through one, as they name its accounts', () => {
    const proxies = failed('proxy_in_use', { proxy: 'Tokyo 1', proxies: 'Taipei, Static IP' });
    expect(describeError(proxies, 'zh-CN')).toEqual({
      title: '代理服务器“Tokyo 1”仍在使用中',
      hint: '要先经过它的代理：Taipei、Static IP。请先让这些代理改为经过别的代理，或直接连接。',
    });
    expect(describeError(proxies, 'en').hint).toContain('Taipei and Static IP');
    const accounts = failed('proxy_in_use', { proxy: 'Tokyo 1', accounts: 'claude1' });
    for (const language of LANGUAGES) {
      expect(describeError(proxies, language).title).toBe(describeError(accounts, language).title);
      expect(describeError(accounts, language).hint).toContain('claude1');
    }
  });
});

describe('Google Chrome that cannot be installed', () => {
  it('is named itself, not Claude Desktop, whose errors it shares', () => {
    platform.windows = false;
    const params = { account: 'claude1', app: 'chrome', reason: 'download' };
    const failed = { code: 'desktop_install_failed' as const, message: 'private details' };
    expect(describeError({ ...failed, params: { account: 'claude1' } }, 'zh-TW').title).toBe(
      '無法在「claude1」的沙箱裡安裝 Claude Desktop',
    );
    expect(describeError({ ...failed, params }, 'zh-TW')).toEqual({
      title: '無法在沙箱裡安裝 Chrome',
      hint: '請確認帳號的代理伺服器可以連線，再試一次。如果一直失敗，請查看記錄檔。',
    });
    const unsupported = { ...failed, code: 'desktop_unsupported' as const, params };
    for (const language of ['zh-CN', 'zh-TW', 'en', 'ja'] as const) {
      for (const error of [{ ...failed, params }, unsupported]) {
        const { title, hint } = describeError(error, language);
        expect(title).toContain('Chrome');
        expect(`${title}${hint}`).not.toMatch(/Claude Desktop|[{}]/);
      }
    }
  });
});

describe('account keyring errors', () => {
  it('name the app whose sign-ins the password protects', () => {
    platform.windows = false;
    const error = { code: 'desktop_keyring_failed' as const, message: 'private details' };
    expect(describeError(error, 'zh-TW')).toEqual({
      title: '無法讀取或儲存保護 Claude Desktop 登入資料的密碼',
      hint: '請確認登入鑰匙圈已解鎖，再試一次。',
    });
    const chrome = { ...error, params: { app: 'chrome' } };
    expect(describeError(chrome, 'zh-TW')).toEqual({
      title: '無法讀取或儲存保護 Google Chrome 登入資料的密碼',
      hint: '請確認登入鑰匙圈已解鎖，再試一次。',
    });
    expect(describeError(chrome, 'en').title).toBe(
      'Couldn’t read or save the password that protects Google Chrome’s sign-ins',
    );
    for (const language of ['zh-CN', 'ja'] as const) {
      expect(describeError(chrome, language).title).toContain('Google Chrome');
      expect(describeError(chrome, language).title).not.toContain('Claude Desktop');
    }
  });
});

describe.each([false, true])(
  'too little room to prepare an account copy on Windows=%s',
  (windows) => {
    const short = {
      code: 'not_enough_disk' as const,
      message: 'private details',
      params: {
        reason: 'archive_workspace',
        drive: 'C',
        needed: '28991029248',
        available: '15032385536',
      },
    };

    it('names the drive and says how much more to free', () => {
      platform.windows = windows;
      expect(describeError(short, 'zh-CN')).toEqual({
        title: 'C 盘空间不足',
        hint: '导出需要约 29 GB，现在只剩 15 GB。请再清出约 14 GB 后重试。',
      });
      expect(describeError(short, 'en')).toEqual({
        title: 'Drive C: doesn’t have enough free space',
        hint: 'The export needs about 29 GB, and only 15 GB is free. Free up about 14 GB more, then try again.',
      });
      expect(describeError(short, 'zh-TW').title).toBe('C 槽空間不足');
      expect(describeError(short, 'zh-TW').hint).toContain('請再清出約 14 GB');
      expect(describeError(short, 'ja').title).toBe('C ドライブの空き容量が足りません');
      expect(describeError(short, 'ja').hint).toContain('あと約 14 GB');
      expect(describeError(short, 'en').hint).not.toContain('private details');
    });

    it('says the disk filled up when the export measured no sizes, and keeps older texts', () => {
      platform.windows = windows;
      const filled = { ...short, params: { reason: 'archive_workspace', drive: 'C' } };
      expect(describeError(filled, 'zh-CN')).toEqual({
        title: 'C 盘空间不足',
        hint: '处理账号副本需要临时空间。请清理空间后重试。',
      });
      const mac = { ...short, params: { reason: 'archive_workspace', available: '500000000' } };
      expect(describeError(mac, 'en')).toEqual({
        title: 'This computer is low on disk space',
        hint: 'Making the copy needs working space, and this disk has 500 MB free. Free up space, then try again.',
      });
      for (const drive of ['', 'c', 'CD', '../C']) {
        const odd = { ...short, params: { ...short.params, drive } };
        expect(describeError(odd, 'en').title).toBe('This computer is low on disk space');
      }
      const enough = { ...short, params: { ...short.params, needed: '1000', available: '2000' } };
      expect(describeError(enough, 'en').hint).toBe(
        'Making the copy needs working space, and this disk has 2 kB free. Free up space, then try again.',
      );
    });
  },
);

describe('a conversation in Claude Desktop', () => {
  const error = (place: string) => ({
    code: 'conversation_in_use' as const,
    message: 'the conversation is open',
    params: { place },
  });

  it('is waited for while it is taken up, not closed somewhere', () => {
    expect(describeError(error('desktop'), 'zh-CN')).toEqual({
      title: '桌面版正在接手这段对话',
      hint: '请等几秒，再重试一次。',
    });
    expect(describeError(error('daemon'), 'zh-CN').title).toBe('这段对话还开着');
  });

  it('is the person’s to decide about while it is open there', () => {
    expect(describeError(error('openInDesktop'), 'zh-CN')).toEqual({
      title: '桌面版里还开着这段对话',
      hint: '两边同时续写，内容会交错在一起。按“重试”选择怎么继续。',
    });
    const unsure = error('openInDesktop');
    const params = { ...unsure.params, unsure: 'true' };
    expect(describeError({ ...unsure, params }, 'zh-CN')).toEqual({
      title: '还不能确定这段对话有没有在别处打开',
      hint: '桌面版那边没有及时回应。按“重试”再查一次。',
    });
  });
});

describe('a conversations folder that is not connected yet', () => {
  it('is why nothing was started, without what the daemon said of it', () => {
    const error = {
      code: 'conversations_not_mounted' as const,
      message: 'private guest details must stay hidden',
    };
    expect(describeError(error, 'zh-CN')).toEqual({
      title: '对话文件夹还没连上',
      hint: '这个账号的沙箱还没连上这台电脑的对话文件夹。现在启动，Claude 可能接到旧的一份，所以没有启动。请过一会儿再试一次。',
    });
  });
});
