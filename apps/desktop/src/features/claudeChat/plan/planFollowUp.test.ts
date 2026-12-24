import { expect, it } from 'vitest';
import { showChat } from '../chatTestKit';
import { defaultPlanFollowMode } from './planFollowUp';

const TAB = 'tab-plan-follow';

it.each([
  ['auto', 'auto'],
  ['default', 'default'],
  ['dontAsk', 'default'],
  ['bypass', 'acceptEdits'],
  [null, 'acceptEdits'],
] as const)('after %s an approved plan goes on in %s', (modeBeforePlan, follow) => {
  showChat(TAB, { modeBeforePlan });
  expect(defaultPlanFollowMode(TAB)).toBe(follow);
});
