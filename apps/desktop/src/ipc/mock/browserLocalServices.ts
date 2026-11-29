import type { Methods } from '../methods';
import type { BrowserLocalService, BrowserLocalServiceTarget } from '../types';
import type { MockRuntime } from './runtime';

type Handlers = {
  [M in
    | 'browser.localServices.list'
    | 'browser.localServices.set'
    | 'browser.localServices.remove']: (params: Methods[M]['params']) => Methods[M]['result'];
};

export function browserLocalServiceHandlers(runtime: MockRuntime): Handlers {
  const rules = new Map<string, BrowserLocalService>();
  const key = (instance: string, target: BrowserLocalServiceTarget, port: number) =>
    `${instance}:${target}:${port}`;
  const validate = (target: BrowserLocalServiceTarget, port: number) => {
    if (
      !['guest', 'host'].includes(target) ||
      !Number.isInteger(port) ||
      port < 1 ||
      port > 65535
    ) {
      runtime.fail('invalid_request', 'invalid local service permission');
    }
  };
  return {
    'browser.localServices.list': ({ instance }) => {
      const id = runtime.findInstance(instance).instance.id;
      return [...rules.values()].filter((rule) => rule.instanceId === id);
    },
    'browser.localServices.set': ({ instance, target, port, enabled }) => {
      const id = runtime.findInstance(instance).instance.id;
      validate(target, port);
      const ruleKey = key(id, target, port);
      if (
        !rules.has(ruleKey) &&
        [...rules.values()].filter((rule) => rule.instanceId === id).length >= 64
      ) {
        runtime.fail('invalid_request', 'too many local service permissions');
      }
      const rule: BrowserLocalService = {
        instanceId: id,
        target,
        port,
        enabled,
        url: `http://${target === 'guest' ? 'localhost' : 'host.cm.localhost'}:${port}`,
      };
      rules.set(ruleKey, rule);
      return rule;
    },
    'browser.localServices.remove': ({ instance, target, port }) => {
      const id = runtime.findInstance(instance).instance.id;
      validate(target, port);
      rules.delete(key(id, target, port));
      return null;
    },
  };
}
