#!/usr/bin/env node
// `npx @qordia/storage-conformance --url <url> --token <token> --other-token <token>`. Tokens can
// come from QORDIA_TOKEN and QORDIA_OTHER_TOKEN instead, which keeps them out of the shell history.
import { parseArgs } from 'node:util';

import { checkService } from './index';

const USAGE = `Usage: storage-conformance --url <url> --token <token> --other-token <token>
  [--bad-token <token>]...

The tokens are two users' access tokens for the service, and bad tokens are ones it must refuse,
such as expired ones. QORDIA_TOKEN and QORDIA_OTHER_TOKEN can give the first two instead.`;

const { values } = parseArgs({
  options: {
    url: { type: 'string' },
    token: { type: 'string', default: process.env['QORDIA_TOKEN'] },
    'other-token': { type: 'string', default: process.env['QORDIA_OTHER_TOKEN'] },
    'bad-token': { type: 'string', multiple: true, default: [] },
  },
});
const { url, token, 'other-token': otherToken, 'bad-token': badTokens } = values;
if (url === undefined || token === undefined || otherToken === undefined) {
  console.error(USAGE);
  process.exit(2);
}

const MARKS = { passed: 'pass', failed: 'FAIL', skipped: 'skip' } as const;
const results = await checkService({ url, token, otherToken, badTokens });
for (const { name, outcome, error } of results) {
  console.log(`${MARKS[outcome]}  ${name}${error === undefined ? '' : `\n      ${error}`}`);
}
const failed = results.filter(({ outcome }) => outcome === 'failed').length;
console.log(failed === 0 ? 'All checks passed.' : `${String(failed)} check(s) failed.`);
process.exitCode = failed === 0 ? 0 : 1;
