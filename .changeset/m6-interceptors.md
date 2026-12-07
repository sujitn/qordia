---
'@qordia/protocol': minor
'@qordia/module': minor
---

Modules granted `broadcasts.intercept` see each app's broadcast before it is delivered, with
`ctx.interceptors.handle(id, handler)`, and may block it: the app then gets `AccessDenied`. While
an interceptor listens, the desk holds each broadcast for its interceptors, in order, each for at
most a second; a handler that fails or is slow lets the broadcast through, and after three
timeouts in a row the interceptor is not asked until the module handles it again. Adds the
`listen_interceptor` and `answer_interceptor` commands and the `interception.requested` event.
