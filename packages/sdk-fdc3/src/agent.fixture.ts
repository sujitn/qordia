import type { AgentMessage } from './messaging';

/**
 * Answers one request, as JSON, the way the desktop agent does: with the request's response
 * type and `payloads[type]` (an empty payload when it has none), to `receive`.
 */
export function answer(
  json: string,
  payloads: Record<string, unknown>,
  receive: (message: AgentMessage) => void,
): void {
  const request = JSON.parse(json) as { type: string; meta: { requestUuid: string } };
  const meta = {
    requestUuid: request.meta.requestUuid,
    responseUuid: crypto.randomUUID(),
    timestamp: new Date(),
  };
  const type = request.type.replace(/Request$/, 'Response');
  receive({ type, meta, payload: payloads[request.type] ?? {} } as AgentMessage);
}
