import { ApiError } from "./errors";

/** An interface of the plugin world as the engine gives it: QuickJS hands it over as the default export. */
export function own<T extends object>(module: T): T {
  return (module as { default?: T }).default ?? module;
}

/**
 * The functions of an interface, answering with `undefined` for every "no value" and throwing an
 * {@link ApiError} when the app refuses the call.
 */
export function wrap<T extends object>(module: T): T {
  const functions = own(module) as Record<string, unknown>;
  const wrapped: Record<string, unknown> = {};
  for (const name of Object.keys(functions)) {
    const value = functions[name];
    if (typeof value === "function") {
      wrapped[name] = (...args: unknown[]) => settle(() => (value as (...args: unknown[]) => unknown)(...args));
    }
  }
  return wrapped as T;
}

/** What `call` answers, with "no value" as `undefined`, and the ApiError it was refused with. */
export function settle<T>(call: () => T): T {
  let answer: unknown;
  try {
    answer = call();
  } catch (error) {
    throw ApiError.from(error);
  }
  if (answer instanceof Promise) {
    return answer.then(absent, (error: unknown) => {
      throw ApiError.from(error);
    }) as T;
  }
  return absent(answer) as T;
}

/** `value` with each `null` in it turned into `undefined`, the one form of "no value" here. */
export function absent<T>(value: T): T {
  if (value === null) {
    return undefined as T;
  }
  if (Array.isArray(value)) {
    for (let index = 0; index < value.length; index++) {
      value[index] = absent(value[index]);
    }
  } else if (isPlainObject(value)) {
    const record = value as Record<string, unknown>;
    for (const key of Object.keys(record)) {
      record[key] = absent(record[key]);
    }
  }
  return value;
}

function isPlainObject(value: unknown): boolean {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const prototype: unknown = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}
