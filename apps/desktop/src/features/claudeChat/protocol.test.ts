import { describe, expect, it } from 'vitest';
import { LineSplitter, parseBridgeLine } from './protocol';

describe('parseBridgeLine', () => {
  it('rejects anything that is not a known, well-formed message', () => {
    for (const line of [
      'not json',
      '[]',
      'null',
      '{"type":"unknown"}',
      '{"type":"hello","protocol":"1","cli":"2.1.325"}',
      '{"type":"permission","id":"","tool":"Bash"}',
      '{"type":"event","event":{"kind":"text","turn":"t"}}',
      '{"type":"event","event":{"kind":"tool_start","id":"a"}}',
      '{"type":"event","event":{"kind":"unheard_of"}}',
      '{"type":"event","event":{"kind":"tokens"}}',
      '{"type":"event","event":{"kind":"tokens","output":"12"}}',
      '{"type":"event","event":{"kind":"tokens","output":-1}}',
      '{"type":"event","event":{"kind":"ultracode","text":"x"}}',
      '{"type":"event","event":{"kind":"ultracode","isOn":"true","text":"x"}}',
      '{"type":"event","event":{"kind":"ultracode","isOn":1,"text":"x"}}',
    ]) {
      expect(parseBridgeLine(line), line).toBeNull();
    }
  });

  it('takes a suggested prompt as one bounded line, and nothing blank or of another shape', () => {
    const parse = (raw: unknown) => parseBridgeLine(JSON.stringify({ type: 'event', event: raw }));
    expect(parse({ kind: 'suggestion', text: '  run\tthe\ntests\u0007 ' })).toEqual({
      type: 'event',
      event: { kind: 'suggestion', text: 'run the tests' },
    });
    expect(parse({ kind: 'suggestion', text: 'x'.repeat(900) })).toEqual({
      type: 'event',
      event: { kind: 'suggestion', text: 'x'.repeat(500) },
    });
    for (const text of ['', ' \n ', 12, null, undefined]) {
      expect(parse({ kind: 'suggestion', text }), String(text)).toBeNull();
    }
  });

  it('tells a question withdrawn by a stop from one moved to the terminal', () => {
    expect(parseBridgeLine('{"type":"permission_cancel","id":"1","reason":"aborted"}')).toEqual({
      type: 'permission_cancel',
      id: '1',
      reason: 'aborted',
    });
    expect(parseBridgeLine('{"type":"permission_cancel","id":"1"}')).toEqual({
      type: 'permission_cancel',
      id: '1',
      reason: 'terminal',
    });
    expect(parseBridgeLine('{"type":"permission_cancel","id":"1","reason":"expired"}')).toEqual({
      type: 'permission_cancel',
      id: '1',
      reason: 'expired',
    });
    // A reason a newer bridge gives is a hand-over to the terminal, as any but a stop was.
    expect(parseBridgeLine('{"type":"permission_cancel","id":"1","reason":"someday"}')).toEqual({
      type: 'permission_cancel',
      id: '1',
      reason: 'terminal',
    });
  });

  it('reads an answer the bridge refused because its request expired', () => {
    expect(parseBridgeLine('{"type":"answer_refused","id":"7","reason":"expired"}')).toEqual({
      type: 'answer_refused',
      id: '7',
    });
    for (const line of [
      '{"type":"answer_refused"}',
      '{"type":"answer_refused","id":""}',
      '{"type":"answer_refused","id":7}',
    ]) {
      expect(parseBridgeLine(line), line).toBeNull();
    }
  });

  it('keeps only sound names in the model list', () => {
    const line = JSON.stringify({
      type: 'event',
      event: { kind: 'models', options: ['opus', 7, '', 'haiku'] },
    });
    expect(parseBridgeLine(line)).toEqual({
      type: 'event',
      event: { kind: 'models', options: ['opus', 'haiku'] },
    });
  });

  it('reads what a subagent\u2019s request ran on, with or without an effort', () => {
    const step = (fields: object) =>
      parseBridgeLine(JSON.stringify({ type: 'event', event: { kind: 'agent_step', ...fields } }));
    expect(step({ agent: 'a1', model: 'claude-opus-5-5', effort: 'high' })).toEqual({
      type: 'event',
      event: { kind: 'agent_step', agent: 'a1', model: 'claude-opus-5-5', effort: 'high' },
    });
    for (const effort of [undefined, null, '', 3, 'x'.repeat(257)]) {
      expect(step({ agent: 'a1', model: 'claude-haiku-5-5', effort }), String(effort)).toEqual({
        type: 'event',
        event: { kind: 'agent_step', agent: 'a1', model: 'claude-haiku-5-5', effort: null },
      });
    }
    expect(step({ agent: 'a1', model: 'm'.repeat(256) })).toMatchObject({
      event: { model: 'm'.repeat(256) },
    });
  });

  it('drops a subagent step that does not say whose it is or what it ran on', () => {
    for (const fields of [
      { model: 'claude-opus-5-5' },
      { agent: 'a1' },
      { agent: '', model: 'claude-opus-5-5' },
      { agent: 'a1', model: '' },
      { agent: 7, model: 'claude-opus-5-5' },
      { agent: 'a1', model: ['claude-opus-5-5'] },
      { agent: 'a'.repeat(257), model: 'claude-opus-5-5' },
      { agent: 'a1', model: 'm'.repeat(257) },
    ]) {
      const line = JSON.stringify({ type: 'event', event: { kind: 'agent_step', ...fields } });
      expect(parseBridgeLine(line), line.slice(0, 80)).toBeNull();
    }
  });

  it('reads a request\u2019s token count', () => {
    expect(parseBridgeLine('{"type":"event","event":{"kind":"tokens","output":12}}')).toEqual({
      type: 'event',
      event: { kind: 'tokens', output: 12 },
    });
  });

  it('reads an Ultracode reply, whose text is often empty and is kept short', () => {
    expect(
      parseBridgeLine('{"type":"event","event":{"kind":"ultracode","isOn":true,"text":"done"}}'),
    ).toEqual({ type: 'event', event: { kind: 'ultracode', isOn: true, text: 'done' } });
    expect(parseBridgeLine('{"type":"event","event":{"kind":"ultracode","isOn":false}}')).toEqual({
      type: 'event',
      event: { kind: 'ultracode', isOn: false, text: '' },
    });
    const long = parseBridgeLine(
      JSON.stringify({
        type: 'event',
        event: { kind: 'ultracode', isOn: true, text: 'x'.repeat(2000) },
      }),
    );
    expect(
      long?.type === 'event' && long.event.kind === 'ultracode' && long.event.text.length,
    ).toBe(500);
  });

  it('reads a command’s arguments, kept short, and takes none for none', () => {
    const report = (extra: object) =>
      parseBridgeLine(
        JSON.stringify({
          type: 'event',
          event: { kind: 'command_output', name: 'effort', text: '', ...extra },
        }),
      );
    expect(report({ args: 'ultracode on' })).toEqual({
      type: 'event',
      event: { kind: 'command_output', name: 'effort', args: 'ultracode on', text: '' },
    });
    for (const missing of [{}, { args: 7 }, { args: null }]) {
      expect(report(missing)).toEqual({
        type: 'event',
        event: { kind: 'command_output', name: 'effort', args: '', text: '' },
      });
    }
    const long = report({ args: 'x'.repeat(2000) });
    expect(
      long?.type === 'event' && long.event.kind === 'command_output' && long.event.args.length,
    ).toBe(100);
  });

  it('keeps to the fields it knows', () => {
    const line = JSON.stringify({
      type: 'event',
      event: { kind: 'text', turn: 't', block: '0.0', text: 'hi', extra: '<img onerror=x>' },
    });
    expect(parseBridgeLine(line)).toEqual({
      type: 'event',
      event: { kind: 'text', turn: 't', block: '0.0', text: 'hi' },
    });
  });

  it('cuts oversized text', () => {
    const line = JSON.stringify({
      type: 'event',
      event: { kind: 'user', text: 'x'.repeat(300 * 1024), origin: 'composer' },
    });
    const message = parseBridgeLine(line);
    expect(
      message?.type === 'event' && message.event.kind === 'user' && message.event.text.length,
    ).toBe(256 * 1024);
  });
});

describe('ready', () => {
  const READY = { type: 'ready', pluginDir: '/home/u/.cache/cm/plugin-1', rendezvous: '/r.json' };
  const ready = (fields: object) => parseBridgeLine(JSON.stringify({ ...READY, ...fields }));

  it('reads where the plugin is, and takes an older bridge’s silence on the rest for unknown', () => {
    expect(ready({ cli: '2.1.325' })).toEqual({
      type: 'ready',
      pluginDir: '/home/u/.cache/cm/plugin-1',
      rendezvous: '/r.json',
      cli: '2.1.325',
      marketplace: null,
    });
  });

  it('takes a null plugin directory as the bridge’s word that the organization seats it', () => {
    expect(ready({ pluginDir: null, marketplace: 'current' })).toEqual({
      type: 'ready',
      pluginDir: null,
      rendezvous: '/r.json',
      cli: null,
      marketplace: 'current',
    });
  });

  it('drops one whose plugin directory is missing or is neither a path nor null', () => {
    for (const pluginDir of [undefined, '', 7, false, ['/p'], { path: '/p' }, 'p'.repeat(257)]) {
      expect(ready({ pluginDir }), JSON.stringify(pluginDir)?.slice(0, 40)).toBeNull();
    }
  });

  it('still needs somewhere to meet the plugin, with or without a directory', () => {
    for (const pluginDir of ['/p', null]) {
      expect(ready({ pluginDir, rendezvous: undefined })).toBeNull();
      expect(ready({ pluginDir, rendezvous: '' })).toBeNull();
    }
  });

  it('reads each thing the bridge can say of the managed directory', () => {
    for (const marketplace of ['installed', 'current', 'repaired', 'unavailable']) {
      expect(ready({ marketplace })).toMatchObject({ marketplace });
    }
  });

  it('takes anything else said of the managed directory for nothing said', () => {
    for (const marketplace of [undefined, null, '', 'broken', 'Installed', 1, true, ['current']]) {
      expect(ready({ marketplace }), JSON.stringify(marketplace)).toMatchObject({
        pluginDir: '/home/u/.cache/cm/plugin-1',
        marketplace: null,
      });
    }
  });
});

describe('hello', () => {
  const hello = (fields: object) =>
    parseBridgeLine(JSON.stringify({ type: 'hello', protocol: 2, cli: '2.1.325', ...fields }));

  it('reads the plugin’s version, where it sits and whether the session is managed', () => {
    expect(hello({ plugin: '0.1.3', tier: 'prepend', managed: true })).toEqual({
      type: 'hello',
      protocol: 2,
      cli: '2.1.325',
      model: null,
      effort: null,
      session: null,
      plugin: '0.1.3',
      tier: 'prepend',
      managed: true,
      baseRef: null,
    });
  });

  it('takes an older plugin’s silence on all three for unknown', () => {
    expect(hello({})).toMatchObject({ plugin: null, tier: null, managed: null });
    expect(hello({ plugin: null, tier: null, managed: null })).toMatchObject({
      plugin: null,
      tier: null,
      managed: null,
    });
  });

  it('keeps a version of up to 32 characters, and none that is longer or not text', () => {
    expect(hello({ plugin: 'v'.repeat(32) })).toMatchObject({ plugin: 'v'.repeat(32) });
    for (const plugin of ['v'.repeat(33), '', 13, true, ['0.1.3'], { version: '0.1.3' }]) {
      expect(hello({ plugin }), JSON.stringify(plugin)).toMatchObject({
        cli: '2.1.325',
        plugin: null,
      });
    }
  });

  it('reads each tier, and takes any other for unknown', () => {
    for (const tier of ['prepend', 'user', 'append', 'builtin']) {
      expect(hello({ tier })).toMatchObject({ tier });
    }
    for (const tier of ['', 'managed', 'User', 'prepend ', 0, true, ['user']]) {
      expect(hello({ tier }), JSON.stringify(tier)).toMatchObject({ cli: '2.1.325', tier: null });
    }
  });

  it('believes only true or false about managed settings', () => {
    expect(hello({ managed: true })).toMatchObject({ managed: true });
    expect(hello({ managed: false })).toMatchObject({ managed: false });
    for (const managed of ['true', 'false', 1, 0, '', [], {}]) {
      expect(hello({ managed }), JSON.stringify(managed)).toMatchObject({
        cli: '2.1.325',
        managed: null,
      });
    }
  });
});

describe('what an organization’s hooks did to an answer', () => {
  const settled = (fields: object) =>
    parseBridgeLine(
      JSON.stringify({ type: 'event', event: { kind: 'permission_settled', ...fields } }),
    );

  it('reads a refusal and a call to confirm in the terminal, each with its reason', () => {
    expect(settled({ id: '7', outcome: 'denied', reason: 'Refused by policy.' })).toEqual({
      type: 'event',
      event: {
        kind: 'permission_settled',
        id: '7',
        outcome: 'denied',
        reason: 'Refused by policy.',
      },
    });
    expect(settled({ id: '8', outcome: 'ask', reason: 'Confirm in the terminal.' })).toEqual({
      type: 'event',
      event: {
        kind: 'permission_settled',
        id: '8',
        outcome: 'ask',
        reason: 'Confirm in the terminal.',
      },
    });
  });

  it('keeps the reason to 300 characters, and takes none for none', () => {
    const long = settled({ id: '7', outcome: 'denied', reason: 'x'.repeat(2000) });
    expect(
      long?.type === 'event' &&
        long.event.kind === 'permission_settled' &&
        long.event.reason.length,
    ).toBe(300);
    for (const reason of [undefined, null, 7, ['no']]) {
      expect(settled({ id: '7', outcome: 'ask', reason }), JSON.stringify(reason)).toEqual({
        type: 'event',
        event: { kind: 'permission_settled', id: '7', outcome: 'ask', reason: '' },
      });
    }
  });

  it('drops one that does not say which request, or says an outcome it does not know', () => {
    for (const fields of [
      { outcome: 'denied' },
      { id: '', outcome: 'denied' },
      { id: 7, outcome: 'denied' },
      { id: 'i'.repeat(257), outcome: 'denied' },
      { id: '7' },
      { id: '7', outcome: 'allowed' },
      { id: '7', outcome: 'deny' },
      { id: '7', outcome: 'Denied' },
      { id: '7', outcome: true },
      { id: '7', outcome: ['ask'] },
    ]) {
      expect(settled(fields), JSON.stringify(fields).slice(0, 60)).toBeNull();
    }
  });

  it('keeps to the fields it knows', () => {
    expect(settled({ id: '7', outcome: 'ask', reason: 'r', tool: 'Bash', input: {} })).toEqual({
      type: 'event',
      event: { kind: 'permission_settled', id: '7', outcome: 'ask', reason: 'r' },
    });
  });
});

describe('a prompt waiting in the terminal', () => {
  const attention = (fields: object) =>
    parseBridgeLine(JSON.stringify({ type: 'event', event: { kind: 'attention', ...fields } }));

  it('reads why Claude Code waits, what it says, and whether the plugin was passed by', () => {
    expect(attention({ reason: 'question', message: 'Which database?', skipped: true })).toEqual({
      type: 'event',
      event: { kind: 'attention', reason: 'question', message: 'Which database?', skipped: true },
    });
    for (const reason of ['question', 'plan', 'permission', 'elicitation']) {
      expect(attention({ reason, message: '', skipped: false })).toEqual({
        type: 'event',
        event: { kind: 'attention', reason, message: '', skipped: false },
      });
    }
  });

  it('takes a missing message for an empty one and keeps a long one to 300 characters', () => {
    for (const message of [undefined, null, 7, ['m']]) {
      expect(attention({ reason: 'plan', message }), JSON.stringify(message)).toMatchObject({
        event: { reason: 'plan', message: '' },
      });
    }
    const long = attention({ reason: 'plan', message: 'x'.repeat(2000) });
    expect(
      long?.type === 'event' && long.event.kind === 'attention' && long.event.message.length,
    ).toBe(300);
  });

  it('takes the plugin not to have been passed by unless it says so', () => {
    expect(attention({ reason: 'permission', message: 'm' })).toEqual({
      type: 'event',
      event: { kind: 'attention', reason: 'permission', message: 'm', skipped: false },
    });
  });

  it('drops one whose word on being passed by is not true or false', () => {
    for (const skipped of ['true', 'false', 1, 0, null, '', [], {}]) {
      expect(attention({ reason: 'question', skipped }), JSON.stringify(skipped)).toBeNull();
    }
  });

  it('drops one that waits for a reason it does not know', () => {
    for (const reason of [undefined, null, '', 'idle', 'idle_prompt', 'Question', 3, ['plan']]) {
      expect(attention({ reason, skipped: true }), JSON.stringify(reason)).toBeNull();
    }
  });
});

describe('LineSplitter', () => {
  const encode = (text: string) => new TextEncoder().encode(text);

  it('joins lines split across chunks, multi-byte characters included', () => {
    const splitter = new LineSplitter();
    const bytes = encode('你好\nsecond');
    expect(splitter.push(bytes.subarray(0, 2))).toEqual([]);
    expect(splitter.push(bytes.subarray(2))).toEqual(['你好']);
    expect(splitter.push(encode(' line\n'))).toEqual(['second line']);
  });

  it('drops a line past the limit and recovers at the next one', () => {
    const splitter = new LineSplitter(8);
    expect(splitter.push(encode('0123456789abcdef'))).toEqual([]);
    expect(splitter.push(encode('more\nok\n'))).toEqual(['ok']);
  });

  it('takes a prompt’s place in the file only under a session-shaped id', () => {
    const ref = '33333333-2222-4333-8444-555555555555';
    expect(
      parseBridgeLine(
        JSON.stringify({ type: 'event', event: { kind: 'user_ref', ref, text: 'hi' } }),
      ),
    ).toEqual({
      type: 'event',
      event: { kind: 'user_ref', ref, text: 'hi' },
    });
    for (const bad of ['../x', '', 7, null]) {
      expect(
        parseBridgeLine(JSON.stringify({ type: 'event', event: { kind: 'user_ref', ref: bad } })),
      ).toBeNull();
    }
  });

  it('reads a copied session, and fails one whose id is not a session id', () => {
    const id = '22222222-2222-4333-8444-555555555555';
    const line = (value: unknown) =>
      parseBridgeLine(
        JSON.stringify({
          type: 'session_copied',
          requestId: 'h-1',
          id: value,
          prompt: 'p',
          images: 2.7,
        }),
      );
    expect(line(id)).toEqual({
      type: 'session_copied',
      requestId: 'h-1',
      id,
      prompt: 'p',
      images: 2,
    });
    expect(line(null)).toMatchObject({ type: 'session_copied', id: null });
    expect(line('--dangerously-skip-permissions')).toEqual({
      type: 'history_failed',
      requestId: 'h-1',
    });
    expect(line(undefined)).toEqual({ type: 'history_failed', requestId: 'h-1' });
  });
});

describe('details and suggestions', () => {
  const parse = (value: unknown) => parseBridgeLine(JSON.stringify(value));
  const DETAIL = { kind: 'fetch', url: 'https://example.com/', code: 200, bytes: 10 };
  const end = (fields: object) =>
    parse({
      type: 'event',
      event: { kind: 'tool_end', id: 't1', isError: false, text: 'ok', agent: null, ...fields },
    });

  it('takes a detail only from a main-loop call that ended well', () => {
    expect(end({ detail: DETAIL })).toMatchObject({ event: { detail: DETAIL } });
    for (const fields of [
      { detail: DETAIL, isError: true },
      { detail: DETAIL, agent: 'agent-1' },
      { detail: { kind: 'fetch', url: 'javascript:alert(1)' } },
      {},
    ]) {
      const message = end(fields);
      expect(message, JSON.stringify(fields)).toMatchObject({ event: { kind: 'tool_end' } });
      expect(message?.type === 'event' && 'detail' in message.event).toBe(false);
    }
  });

  it('reads a permission’s suggestions, and none for a question or a plan', () => {
    const suggestion = { type: 'setMode', mode: 'acceptEdits', destination: 'session' };
    const permission = (fields: object) =>
      parse({ type: 'permission', id: '7', tool: 'Bash', input: {}, ...fields });
    expect(permission({ suggestions: [suggestion, 'bad'] })).toMatchObject({
      suggestions: [suggestion, null],
    });
    expect(permission({})).toMatchObject({ suggestions: [] });
    expect(permission({ kind: 'plan', suggestions: [suggestion] })).toMatchObject({
      suggestions: [],
    });
  });
});
