import { constants, lstatSync, mkdirSync, realpathSync } from 'node:fs';
import fs from 'node:fs/promises';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';

const FILE_LIMIT = 128 * 1024 * 1024;
const textPath = (value) => typeof value === 'string' && value.length > 0
  && value.length <= 4096 && !/[\u0000-\u001f\u007f]/.test(value);
const inside = (file, root) => file === root || file.startsWith(root + path.sep);
const identity = (info) => `${info.dev}:${info.ino}:${info.birthtimeNs}`;
const stamp = (info) => `${identity(info)}:${info.size}:${info.mtimeNs}:${info.ctimeNs}`;

function windowsParts(value) {
  return value.split(/[\\/]/).every((part) => {
    const stem = part.split('.')[0].toUpperCase();
    return part && part !== '.' && part !== '..' && !/[.: ]$/.test(part)
      && !/[:<>"|?*\u0000-\u001f\u007f]/.test(part)
      && !['CON', 'PRN', 'AUX', 'NUL', 'CONIN$', 'CONOUT$'].includes(stem)
      && !/^(COM|LPT)[1-9]$/.test(stem);
  });
}

export function hostPath(value, windows = process.platform === 'win32') {
  if (!textPath(value)) throw new Error('Invalid filesystem path');
  if (!windows) return value;
  const guest = /^\/mnt\/cm-host\/([a-zA-Z])\/(.*)$/.exec(value);
  if (guest) value = `${guest[1].toUpperCase()}:\\${guest[2].replaceAll('/', '\\')}`;
  if (value.startsWith('\\\\?\\')) value = value.slice(4);
  const local = /^([a-zA-Z]):[\\/](.*)$/.exec(value);
  if (!local || local[2] && !windowsParts(local[2])) throw new Error('Only canonical local-drive paths are supported');
  return `${local[1].toUpperCase()}:\\${local[2].replaceAll('/', '\\')}`;
}

function directory(value, create = false) {
  value = hostPath(value);
  if (!textPath(value) || !path.isAbsolute(value)) throw new Error('Invalid private directory');
  if (create) {
    directory(path.dirname(value));
    try { mkdirSync(value, { mode: 0o700 }); }
    catch (error) { if (error.code !== 'EEXIST') throw error; }
  }
  const found = lstatSync(value, { bigint: true });
  if (!found.isDirectory() || found.isSymbolicLink() || hostPath(realpathSync(value)) !== value) {
    throw new Error('Directory identity is not canonical');
  }
  return { path: value, identity: identity(found) };
}

function sharedDirectory(value) {
  value = hostPath(value);
  if (!path.isAbsolute(value) || path.resolve(value) !== value || path.normalize(value) !== value) {
    throw new Error('Invalid shared directory');
  }
  return Object.freeze({ path: value });
}

export function trustedArguments(argv) {
  if (argv.length !== 4) throw new Error('Expected managed runtime arguments');
  const options = new Map();
  for (let index = 0; index < argv.length; index += 2) {
    if (!['--state-dir', '--roots-json'].includes(argv[index]) || options.has(argv[index])) {
      throw new Error('Unknown managed runtime argument');
    }
    options.set(argv[index], argv[index + 1]);
  }
  const state = directory(options.get('--state-dir'));
  const rootsText = options.get('--roots-json');
  if (typeof rootsText !== 'string' || rootsText.length > 256 * 1024) throw new Error('Too many filesystem roots');
  const rawRoots = JSON.parse(rootsText);
  if (!Array.isArray(rawRoots) || rawRoots.length > 128) throw new Error('Invalid filesystem roots');
  const roots = Object.freeze(rawRoots.map((root) => sharedDirectory(root)));
  const connection = randomUUID();
  const artifactRoot = directory(path.join(state.path, 'artifacts'), true);
  const temporaryRoot = directory(path.join(state.path, 'tmp'), true);
  const artifacts = directory(path.join(artifactRoot.path, connection), true);
  const temporary = directory(path.join(temporaryRoot.path, connection), true);
  for (const name of ['TMPDIR', 'TEMP', 'TMP']) process.env[name] = temporary.path;
  process.chdir(state.path);
  return new FileAccess(state, roots, artifacts, temporary);
}

export class FileAccess {
  #verifyRoots;

  constructor(state, roots, artifacts, temporary) {
    this.state = state;
    this.roots = roots;
    this.artifacts = artifacts;
    this.temporary = temporary;
  }

  setRootVerifier(verifier) {
    if (this.#verifyRoots || typeof verifier !== 'function') throw new Error('Invalid root verifier');
    this.#verifyRoots = verifier;
  }

  async #unchanged() {
    if (this.roots.length && (!this.#verifyRoots || await this.#verifyRoots() !== true)) {
      throw new Error('Filesystem roots could not be verified');
    }
    for (const original of [this.state, this.artifacts, this.temporary]) {
      if (directory(original.path).identity !== original.identity) throw new Error('Filesystem root changed');
    }
  }

  async #readCopy(value, budget) {
    if (!textPath(value)) throw new Error('Invalid input file');
    if (value.startsWith('file:')) value = fileURLToPath(value);
    value = hostPath(value);
    if (!path.isAbsolute(value) || /^[a-z]+:\/\//i.test(value)) throw new Error('Remote files are unavailable');
    const canonical = hostPath(await fs.realpath(value));
    const allowed = [...this.roots, this.artifacts, this.temporary];
    if (!allowed.some((root) => inside(canonical, root.path))) throw new Error('Input outside roots');
    const before = await fs.lstat(canonical, { bigint: true });
    if (!before.isFile() || before.isSymbolicLink() || before.nlink !== 1n || before.size > BigInt(budget.remaining)) {
      throw new Error('Unsafe input file');
    }
    budget.remaining -= Number(before.size);
    const input = await fs.open(canonical, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0)
      | (constants.O_NONBLOCK ?? 0));
    const suffix = /^\.[a-zA-Z0-9]{1,24}$/.test(path.extname(canonical)) ? path.extname(canonical) : '';
    const target = path.join(this.artifacts.path, `${randomUUID()}${suffix}`);
    let output;
    let owned;
    try {
      if (stamp(await input.stat({ bigint: true })) !== stamp(before)) throw new Error('Input identity changed');
      output = await fs.open(target, 'wx', 0o600);
      owned = identity(await output.stat({ bigint: true }));
      const buffer = Buffer.alloc(64 * 1024);
      let offset = 0;
      for (;;) {
        const { bytesRead } = await input.read(buffer, 0, buffer.length, offset);
        if (!bytesRead) break;
        offset += bytesRead;
        if (offset > FILE_LIMIT) throw new Error('Input exceeds limit');
        let written = 0;
        while (written < bytesRead) {
          const result = await output.write(buffer, written, bytesRead - written);
          if (!result.bytesWritten) throw new Error('Short private file write');
          written += result.bytesWritten;
        }
      }
      await this.#unchanged();
      if (BigInt(offset) !== before.size || stamp(await input.stat({ bigint: true })) !== stamp(before)
          || stamp(await fs.lstat(canonical, { bigint: true })) !== stamp(before)
          || hostPath(await fs.realpath(value)) !== canonical) throw new Error('Input changed during copy');
      await output.sync();
      return target;
    } catch (error) {
      await output?.close();
      output = undefined;
      const found = await fs.lstat(target, { bigint: true }).catch(() => undefined);
      if (owned && found && identity(found) === owned) await fs.unlink(target);
      throw error;
    } finally {
      await input.close();
      await output?.close();
    }
  }

  async #writePath(value) {
    if (!textPath(value)) throw new Error('Invalid output file');
    if (process.platform === 'win32') {
      if (path.isAbsolute(value)) value = hostPath(value);
      else if (!windowsParts(value)) throw new Error('Invalid Windows output path');
    }
    const target = path.resolve(this.artifacts.path, value);
    if (![this.artifacts, this.temporary].some((root) => inside(target, root.path))) {
      throw new Error('Output outside private artifacts');
    }
    let existing = target;
    for (;;) {
      try {
        const found = await fs.lstat(existing, { bigint: true });
        if (found.isSymbolicLink() || hostPath(await fs.realpath(existing)) !== existing) {
          throw new Error('Output follows a link');
        }
        if (existing === target && (!found.isFile() && !found.isDirectory() || found.nlink > 1n && found.isFile())) {
          throw new Error('Unsafe output file');
        }
        break;
      } catch (error) {
        if (error.code !== 'ENOENT') throw error;
        existing = path.dirname(existing);
      }
    }
    return target;
  }

  async prepare(message) {
    if (message.method === 'initialize' && message.params?.capabilities?.roots) {
      message = structuredClone(message);
      delete message.params.capabilities.roots;
    }
    if (message.method !== 'tools/call') return message;
    if (message.params?.name === 'upload_file') {
      const error = new Error('File uploads are unavailable for managed browsers.');
      error.code = 'CM_UPLOAD_UNAVAILABLE';
      throw error;
    }
    if (message.params?.name === 'new_page'
        && message.params.arguments && Object.hasOwn(message.params.arguments, 'isolatedContext')) {
      const error = new Error('Managed DevTools uses the current account browser profile; omit isolatedContext.');
      error.code = 'CM_CONTEXT_UNAVAILABLE';
      throw error;
    }
    await this.#unchanged();
    const params = message.params;
    const args = params?.arguments;
    if (!args || typeof args !== 'object' || Array.isArray(args)) return message;
    const result = structuredClone(message);
    const copied = result.params.arguments;
    const budget = { remaining: FILE_LIMIT };
    for (const [name, value] of Object.entries(args)) {
      if (['sourcePath', 'baseFilePath', 'currentFilePath'].includes(name)
          || name === 'filePath' && /^(get|query|close|compare)_.*heap/.test(params.name)) {
        copied[name] = await this.#readCopy(value, budget);
      } else if (['filePath', 'outputDirPath', 'requestFilePath', 'responseFilePath'].includes(name)) {
        copied[name] = await this.#writePath(value);
      }
    }
    return result;
  }
}
