import { ok } from 'node:assert/strict';
import { randomUUID } from 'node:crypto';

import type { DocumentPage } from '@qordia/protocol';
import { Limit, documentKinds, isCapabilities, isDocumentPage } from '@qordia/protocol/storage';

import { type Answer, type Request, call, etagOf, expect, path } from './http';

/** A storage service to check, and the access tokens of two of its users. */
export interface ServiceUnderTest {
  /** Its URL, such as `https://storage.example.com`, without `/v1`. */
  readonly url: string;
  readonly token: string;
  /** Another user's token. */
  readonly otherToken: string;
  /** Tokens that it must refuse, such as expired ones or those for another service. */
  readonly badTokens?: readonly string[];
}

/** What a check found. */
export interface Result {
  readonly name: string;
  readonly outcome: 'passed' | 'failed' | 'skipped';
  /** Why it failed. */
  readonly error?: string;
}

/** What a check has. */
export interface Context extends Required<ServiceUnderTest> {
  /** A desk of the check's own, so checks never see each other's documents. */
  readonly desk: string;
  /** Calls the service with the first user's token, unless `request` has another. */
  call(method: string, at: string, request?: Request): Promise<Answer>;
}

export type Check = (context: Context) => Promise<void>;

/** A document with a revision of the desk `conformance`. */
export const document = (value: unknown) =>
  JSON.stringify({ revision: { at: 1, by: 'conformance' }, value });

/** Creates the document at `at`, as the user of `token`, and returns its ETag. */
export async function create(
  context: Context,
  at: string,
  body = document(1),
  token = context.token,
): Promise<string> {
  const answer = await context.call('PUT', at, { token, headers: { 'if-none-match': '*' }, body });
  expect(answer, 204);
  return etagOf(answer);
}

/** The page in `answer`. */
export function pageOf(answer: Answer): DocumentPage {
  expect(answer, 200);
  const page: unknown = JSON.parse(answer.text);
  ok(isDocumentPage(page), `${answer.text.slice(0, 200)} is no page`);
  return page;
}

/** Does `work` for each item, a few at a time. */
export async function each<T>(items: readonly T[], work: (item: T) => Promise<unknown>) {
  const batch = 16;
  for (let start = 0; start < items.length; start += batch) {
    await Promise.all(items.slice(start, start + batch).map(work));
  }
}

/** Whether the service at `url` says it has streams of changes. */
async function streams(url: string, token: string): Promise<boolean> {
  const answer = await call(url, 'GET', 'v1/capabilities', { token });
  try {
    const found: unknown = JSON.parse(answer.text);
    return isCapabilities(found) && found.live;
  } catch {
    // Its check of capabilities says why.
    return false;
  }
}

/** Removes the documents of both users on the desk of `context`. */
async function empty(context: Context): Promise<void> {
  const pages = Limit.documentsPerPlace / Limit.documentsPerPage + 1;
  for (const token of [context.token, context.otherToken]) {
    for (const kind of documentKinds) {
      const place = path(context.desk, 'user', kind);
      for (let page = 0; page < pages; page += 1) {
        const found = pageOf(await context.call('GET', place, { token }));
        const kept: string[] = [];
        await each(found.documents, async ({ key, etag }) => {
          const headers = { 'if-match': etag };
          const at = path(context.desk, 'user', kind, key);
          const answer = await context.call('DELETE', at, { token, headers });
          if (answer.status !== 204) kept.push(key);
        });
        // Another page would be the same, if this one stays.
        if (found.next === undefined || kept.length > 0) break;
      }
    }
  }
}

/**
 * Runs `checks` on `service`, and `streaming` too if it has streams of changes, each on a desk of
 * its own, and removes what they wrote.
 */
export async function run(
  service: ServiceUnderTest,
  checks: Readonly<Record<string, Check>>,
  streaming: Readonly<Record<string, Check>>,
): Promise<Result[]> {
  const { token, otherToken, badTokens = [] } = service;
  const url = service.url.replace(/\/+$/, '');
  const live = await streams(url, token);
  const skipped = Object.keys(live ? {} : streaming).map((name) => ({
    name,
    outcome: 'skipped' as const,
  }));
  const results: Result[] = [];
  const run = randomUUID();
  for (const [index, [name, check]] of Object.entries({
    ...checks,
    ...(live ? streaming : {}),
  }).entries()) {
    const context: Context = {
      url,
      token,
      otherToken,
      badTokens,
      desk: `conformance-${run}-${String(index)}`,
      call: (method, at, request = {}) => call(url, method, at, { token, ...request }),
    };
    try {
      await check(context);
      results.push({ name, outcome: 'passed' });
    } catch (error) {
      results.push({ name, outcome: 'failed', error: String(error) });
    } finally {
      await empty(context).catch(() => undefined);
    }
  }
  return [...results, ...skipped];
}
