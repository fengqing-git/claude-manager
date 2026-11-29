import { describe, expect, it } from 'vitest';
import { firstJsonObject, parseCreatedJobs, parseDelegateReply, refusalOf } from './delegateResult';

describe('the delegate reply', () => {
  it('reads the job from a bare JSON object', () => {
    expect(
      parseDelegateReply(
        '{"job":"t7k2a","helper":"Lucky","branch":"cm/lucky/t7k2a","worktree":"/w","base":"main","state":"starting"}',
      ),
    ).toEqual({ job: 't7k2a', branch: 'cm/lucky/t7k2a' });
  });

  it('finds the first object among words, past braces in prose and inside strings', () => {
    const text =
      'Use {name} below.\n{"job": "t3q9b", "note": "kept {uncommitted} changes out", "branch": "cm/a/t3q9b"}\n{"job": "t0000"}';
    expect(parseDelegateReply(text)).toEqual({ job: 't3q9b', branch: 'cm/a/t3q9b' });
  });

  it('reads the answer from inside MCP content, should the text carry it whole', () => {
    expect(
      parseDelegateReply('[{"type":"text","text":"{\\"job\\":\\"t7k2a\\",\\"branch\\":\\"b\\"}"}]'),
    ).toEqual({ job: 't7k2a', branch: 'b' });
  });

  it('takes escaped quotes inside strings in its stride', () => {
    expect(firstJsonObject('{"note": "said \\"stop\\" {"}, more')).toEqual({
      note: 'said "stop" {',
    });
  });

  it('reads a refusal in the daemon’s own words', () => {
    expect(refusalOf('{"error":"Lucky is not on this account’s list"}')).toBe(
      'Lucky is not on this account’s list',
    );
    expect(refusalOf(' plain words ')).toBe('plain words');
  });

  it('gives nothing for a refusal, a broken object, or a job id of another shape', () => {
    expect(parseDelegateReply('Lucky is not an account this one may hand tasks to')).toBeNull();
    expect(parseDelegateReply('{"job": "t7k2a"')).toBeNull();
    expect(parseDelegateReply('{"job": "../../etc"}')).toBeNull();
    expect(parseDelegateReply('{"job": 7}')).toBeNull();
    expect(parseDelegateReply('{"job": "t7k2"}')).toBeNull();
    expect(parseDelegateReply('[{"job": "t7k2a"}]')).toEqual({ job: 't7k2a', branch: null });
  });
});

describe('the create_tasks reply', () => {
  it('reads the tasks it added, as ids or objects that name them', () => {
    expect(
      parseCreatedJobs('{"jobs":["t1a2b",{"job":"t3c4d","number":12},{"id":"t5e6f"},{"x":1}]}'),
    ).toEqual(['t1a2b', 't3c4d', 't5e6f']);
    expect(parseCreatedJobs('{"error":"no folder"}')).toBeNull();
  });
});
