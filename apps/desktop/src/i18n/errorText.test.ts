import { describe, expect, it, vi } from 'vitest';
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

describe('a conversation Claude Desktop is taking up', () => {
  it('is waited for, not closed somewhere', () => {
    const error = (place: string) => ({
      code: 'conversation_in_use' as const,
      message: 'the conversation is open',
      params: { place },
    });
    expect(describeError(error('desktop'), 'zh-CN')).toEqual({
      title: '桌面版正在接手这段对话',
      hint: '请等几秒，再重试一次。',
    });
    expect(describeError(error('daemon'), 'zh-CN').title).toBe('这段对话还开着');
  });
});
