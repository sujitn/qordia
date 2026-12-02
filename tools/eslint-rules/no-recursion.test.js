// @ts-check
import { RuleTester } from 'eslint';
import { describe, it } from 'vitest';

import rule from './no-recursion.js';

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const recursion = [{ messageId: 'recursion' }];

new RuleTester().run('no-recursion', rule, {
  valid: [
    'function a() { return b(); } function b() { return 1; }',
    'const f = () => g(); const g = () => 1;',
    'class C { close() { close(); } }',
    'class C { open() { this.close(); } close() {} }',
    'class C { #close() {} close() { this.#close(); } }',
    'function outer() { return inner(); function inner() { return 1; } }',
    'const run = () => [1, 2].map((n) => n * 2);',
  ],
  invalid: [
    { code: 'function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); }', errors: recursion },
    { code: 'const walk = (n) => { if (n) walk(n.next); };', errors: recursion },
    { code: 'const walk = function (n) { if (n) walk(n.next); };', errors: recursion },
    { code: 'class T { visit(n) { this.visit(n.child); } }', errors: recursion },
    { code: 'const o = { visit(n) { this.visit(n.child); } };', errors: recursion },
    { code: 'class T { #visit(n) { this.#visit(n.child); } }', errors: recursion },
    { code: 'function a() { const b = () => a(); return b; }', errors: recursion },
  ],
});
