const PENDING_LIMIT = 8;
const TIMEOUT_MS = 30_000;
const REQUEST_LIMIT = 1024;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const object = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
const exact = (value, keys) => object(value) && Object.keys(value).length === keys.length
  && keys.every((key) => Object.hasOwn(value, key));
const targetPort = (value) => ['guest', 'host'].includes(value.target)
  && Number.isInteger(value.port) && value.port >= 1 && value.port <= 65535;
const MESSAGES = {
  permission_denied: 'Chrome DevTools access is not enabled for this account.',
  unavailable: 'Local website management is unavailable. Try again when the account is ready.',
  invalid_request: 'Invalid local website parameters.',
  cancelled: 'The local website request was cancelled. A change that already started may complete; list the rules before retrying.',
  busy: 'Too many local website requests are pending. Wait for them to finish.',
  timeout: 'The local website request timed out; its outcome is unknown. List the rules before retrying.',
  closed: 'The local website connection is closed.',
};
const REMOTE_ERRORS = ['permission_denied', 'unavailable', 'invalid_request', 'cancelled'];

export class LocalServiceError extends Error {
  constructor(code) {
    super(MESSAGES[code] ?? MESSAGES.unavailable);
    this.code = code;
  }
}

export function validLocalServiceParams(method, params) {
  if (method === 'list') return exact(params, []);
  return (method === 'set' && exact(params, ['target', 'port', 'enabled'])
      && typeof params.enabled === 'boolean' || method === 'remove' && exact(params, ['target', 'port']))
    && targetPort(params);
}

function service(value) {
  return exact(value, ['instanceId', 'target', 'port', 'enabled', 'url'])
    && typeof value.instanceId === 'string' && UUID.test(value.instanceId)
    && value.instanceId !== '00000000-0000-0000-0000-000000000000'
    && targetPort(value) && typeof value.enabled === 'boolean'
    && value.url === `http://${value.target === 'guest' ? 'localhost' : 'host.cm.localhost'}:${value.port}`;
}

function validResult(method, params, result) {
  if (method === 'remove') return exact(result, ['removed']) && result.removed === true;
  if (method === 'set') return service(result) && result.target === params.target
    && result.port === params.port && result.enabled === params.enabled;
  if (!exact(result, ['services']) || !Array.isArray(result.services) || result.services.length > 64
      || !result.services.every(service)) return false;
  return new Set(result.services.map((item) => `${item.target}:${item.port}`)).size === result.services.length
    && new Set(result.services.map((item) => item.instanceId)).size <= 1;
}

export class LocalServiceRequests {
  #send;
  #pending = new Map();
  #nextId = 1;
  #closed = false;
  #account;

  constructor(send) { this.#send = send; }

  request(method, params, signal) {
    if (!validLocalServiceParams(method, params)) return Promise.reject(new LocalServiceError('invalid_request'));
    if (this.#closed) return Promise.reject(new LocalServiceError('closed'));
    if (signal?.aborted) return Promise.reject(new LocalServiceError('cancelled'));
    if (this.#pending.size >= PENDING_LIMIT) return Promise.reject(new LocalServiceError('busy'));
    if (!Number.isSafeInteger(this.#nextId)) return Promise.reject(new LocalServiceError('unavailable'));
    const id = this.#nextId++;
    const message = { id, method, params: structuredClone(params) };
    if (Buffer.byteLength(JSON.stringify(message)) > REQUEST_LIMIT) {
      return Promise.reject(new LocalServiceError('invalid_request'));
    }
    return new Promise((resolve, reject) => {
      const pending = { method, params: message.params, resolve, reject, signal, settled: false };
      pending.abort = () => this.#settle(pending, new LocalServiceError('cancelled'));
      pending.timer = setTimeout(() => this.#settle(pending, new LocalServiceError('timeout')), TIMEOUT_MS);
      this.#pending.set(id, pending);
      signal?.addEventListener('abort', pending.abort, { once: true });
      Promise.resolve(this.#send(message)).catch(() => this.stop());
    });
  }

  #settle(pending, error, result) {
    if (pending.settled) return;
    // Keep cancelled/timed-out IDs within the same bounded table until their host reply arrives.
    pending.settled = true;
    clearTimeout(pending.timer);
    pending.signal?.removeEventListener('abort', pending.abort);
    if (error) pending.reject(error);
    else pending.resolve(result);
  }

  receive(message) {
    const success = exact(message, ['id', 'result']);
    const failure = exact(message, ['id', 'error']);
    if ((!success && !failure) || !Number.isSafeInteger(message.id) || message.id <= 0
        || !this.#pending.has(message.id)) throw new Error('Invalid local website response');
    const pending = this.#pending.get(message.id);
    if (failure) {
      if (!exact(message.error, ['code', 'message']) || !REMOTE_ERRORS.includes(message.error.code)
          || typeof message.error.message !== 'string' || !message.error.message.length
          || message.error.message.length > 256 || /[\u0000-\u001f\u007f]/.test(message.error.message)) {
        throw new Error('Invalid local website error');
      }
    } else {
      if (!validResult(pending.method, pending.params, message.result)) throw new Error('Invalid local website result');
      const account = pending.method === 'set' ? message.result.instanceId : message.result.services?.[0]?.instanceId;
      if (account && this.#account && account !== this.#account) throw new Error('Local website account changed');
      if (account) this.#account = account;
    }
    this.#pending.delete(message.id);
    this.#settle(pending, failure ? new LocalServiceError(message.error.code) : undefined, message.result);
  }

  stop() {
    this.#closed = true;
    for (const pending of this.#pending.values()) this.#settle(pending, new LocalServiceError('closed'));
    this.#pending.clear();
  }
}
