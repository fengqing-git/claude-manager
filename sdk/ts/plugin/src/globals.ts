import { now } from "./clock";

// A plugin has no clock of the engine's own: without this, `Date.now()` and `new Date()` would end
// the plugin. (There is no `console` either; use `log`. Code that names `console`, `setTimeout`
// and the like makes jco import interfaces the app does not give, and the plugin does not load.)

const Native = Date;
const PluginDate = function (this: unknown, ...args: unknown[]): Date | string {
  if (new.target === undefined) {
    return new Native(now()).toString();
  }
  return args.length === 0 ? new Native(now()) : new (Native as new (...args: unknown[]) => Date)(...args);
} as unknown as DateConstructor;
Object.setPrototypeOf(PluginDate, Native);
Object.defineProperty(PluginDate, "prototype", { value: Native.prototype });
Object.defineProperty(PluginDate, "now", { value: now, writable: true, configurable: true });
globalThis.Date = PluginDate;
