import { LocalServiceError, validLocalServiceParams } from './cm-local-services.mjs';

const METHODS = new Map([
  ['list_local_services', 'list'], ['set_local_service', 'set'], ['remove_local_service', 'remove'],
]);

export const isLocalServiceTool = (name) => METHODS.has(name);

function result(value) {
  return { content: [{ type: 'text', text: JSON.stringify(value) }], structuredContent: value };
}

export function registerLocalServiceTools(managed, zod, requests) {
  const sdk = managed.server;
  const protocol = sdk?.server;
  const original = protocol?._getRequestHandler?.('tools/call');
  if (typeof original !== 'function' || typeof sdk.registerTool !== 'function'
      || typeof protocol.setRequestHandler !== 'function' || typeof protocol.projectCallToolResult !== 'function') {
    throw new Error('The pinned MCP SDK tool interface is unavailable');
  }
  const fields = { target: zod.enum(['guest', 'host']), port: zod.number().int().min(1).max(65535) };
  const schemas = {
    list: zod.object({}).strict(),
    set: zod.object({ ...fields, enabled: zod.boolean() }).strict(),
    remove: zod.object(fields).strict(),
  };
  const descriptions = {
    list: 'List this account\'s local website rules. Does not open a browser. '
      + 'guest means this account\'s Linux localhost; host means host.cm.localhost on the Mac or Windows host.',
    set: 'Add or enable/disable one local website port for this account. For a Linux development server, first call '
      + 'set_local_service({target:"guest",port:8765,enabled:true}), then new_page({url:"http://localhost:8765"}). '
      + 'Use host.cm.localhost for target:"host". '
      + 'There is no separate manual port approval. A change briefly reconnects all local website connections '
      + 'for this account; external websites and other accounts are unaffected.',
    remove: 'Remove one local website rule for this account. '
      + 'A change briefly reconnects all local website connections for this account; '
      + 'external websites and other accounts are unaffected.',
  };
  const execute = async (method, args, context) => {
    if (!validLocalServiceParams(method, args)) {
      return { ...result({ code: 'invalid_request', message: 'Invalid local website parameters.' }), isError: true };
    }
    try { return result(await requests.request(method, args, context?.mcpReq?.signal)); }
    catch (error) {
      const safe = error instanceof LocalServiceError ? error : new LocalServiceError('unavailable');
      return { ...result({ code: safe.code, message: safe.message }), isError: true };
    }
  };
  for (const [name, method] of METHODS) {
    sdk.registerTool(name, {
      description: descriptions[method], inputSchema: schemas[method],
      annotations: { readOnlyHint: method === 'list', destructiveHint: method !== 'list',
        idempotentHint: method === 'list', openWorldHint: false },
    }, (args, context) => execute(method, args, context));
  }
  // Upstream owns a separate tool map; preserve its handler for every existing tool.
  protocol.setRequestHandler('tools/call', async (request, context) => {
    const method = METHODS.get(request.params.name);
    if (!method) return original.call(protocol, request, context);
    const output = await execute(method, request.params.arguments ?? {}, context);
    return protocol.projectCallToolResult(output, undefined);
  });
}
