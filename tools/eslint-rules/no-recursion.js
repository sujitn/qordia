// @ts-check
/**
 * `qordia/no-recursion`: a function must not call itself (Power of 10, rule 1). It catches
 * direct recursion, including through a nested closure, for named functions, functions
 * assigned to a variable, and methods called through `this`. Recursion through a second
 * function (a calls b calls a) is left to review.
 *
 * ESLint's `no-restricted-syntax` cannot express this, because a selector cannot compare a
 * call with the name of the function it sits in.
 */

/** @typedef {import('eslint').Rule.Node} Node */
/** @typedef {{ name: string, method: boolean }} Frame */

/**
 * The name a function can call itself by, or null for an anonymous function.
 * @param {Node} node
 * @returns {Frame | null}
 */
function frameOf(node) {
  const declared = node.type === 'FunctionDeclaration' || node.type === 'FunctionExpression';
  if (declared && node.id) {
    return { name: node.id.name, method: false };
  }
  // eslint's types allow a null parent (the Program node); a function always has one.
  const parent = node.parent;
  if (parent === null) {
    return null;
  }
  if (parent.type === 'VariableDeclarator' && parent.id.type === 'Identifier') {
    return { name: parent.id.name, method: false };
  }
  return memberFrame(parent);
}

/**
 * The frame of a function that is a class or object member, such as `visit() {}`.
 * @param {Node} parent
 * @returns {Frame | null}
 */
function memberFrame(parent) {
  const isMember =
    parent.type === 'MethodDefinition' ||
    parent.type === 'PropertyDefinition' ||
    parent.type === 'Property';
  return isMember ? memberName(parent.key) : null;
}

/**
 * A method frame for `name` or `#name`; private names keep their `#`.
 * @param {import('estree').Node} key
 * @returns {Frame | null}
 */
function memberName(key) {
  if (key.type === 'Identifier') {
    return { name: key.name, method: true };
  }
  if (key.type === 'PrivateIdentifier') {
    return { name: `#${key.name}`, method: true };
  }
  return null;
}

/**
 * `f()` calls a function; `this.f()` calls a method.
 * @param {import('estree').CallExpression} call
 * @returns {Frame | null}
 */
function calleeOf(call) {
  const callee = call.callee;
  if (callee.type === 'Identifier') {
    return { name: callee.name, method: false };
  }
  const onThis = callee.type === 'MemberExpression' && callee.object.type === 'ThisExpression';
  return onThis ? memberName(callee.property) : null;
}

/** @type {import('eslint').Rule.RuleModule} */
const rule = {
  meta: {
    type: 'problem',
    docs: { description: 'Disallow recursion; use an explicit loop or work-list.' },
    schema: [],
    messages: {
      recursion: "'{{name}}' calls itself. Use an explicit loop or work-list instead.",
    },
  },
  create(context) {
    /** @type {(Frame | null)[]} */
    const stack = [];
    return {
      ':function'(/** @type {Node} */ node) {
        stack.push(frameOf(node));
      },
      ':function:exit'() {
        stack.pop();
      },
      CallExpression(node) {
        const callee = calleeOf(node);
        const recursive =
          callee !== null &&
          stack.some((f) => f !== null && f.name === callee.name && f.method === callee.method);
        if (recursive) {
          context.report({ node, messageId: 'recursion', data: { name: callee.name } });
        }
      },
    };
  },
};

export default rule;
