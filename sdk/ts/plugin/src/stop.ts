let stoppingNow = false;
let signal: () => void = () => {};
const stopped = new Promise<void>((resolve) => {
  signal = resolve;
});

/** Whether the app has asked the plugin to stop. */
export function stopping(): boolean {
  return stoppingNow;
}

export function stopNow(): void {
  stoppingNow = true;
  signal();
}

/** `promise`'s value, or `undefined` as soon as the plugin is stopping, whichever comes first. */
export function unlessStopping<T>(promise: PromiseLike<T>): Promise<{ value: T } | undefined> {
  if (stoppingNow) {
    return Promise.resolve(undefined);
  }
  return Promise.race([Promise.resolve(promise).then((value) => ({ value })), stopped.then(() => undefined)]);
}
