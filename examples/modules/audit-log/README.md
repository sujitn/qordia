# Audit log

An example module. Its interceptor sees each context the desk's apps broadcast before any app gets
it, logs it in the module's window and lets it through. It uses only public packages:
`@qordia/module` and `@qordia/ui-kit`, and its test runs it on the real runtime, compiled to
WebAssembly, with `@qordia/testing`.

`pnpm dev:audit` builds it into `dist/index.js` and runs
[`examples/audit-desk.json`](../../audit-desk.json), which lists it after Qordia's own modules.
Pick a trade in the blotter, then **Show the audit log** in the tray menu. In this repository it
bundles the SDK from source (`--conditions=@qordia/source`); a module outside it needs no such
flag.

See [intercepting broadcasts](../../../docs/modules.md#intercepting-broadcasts).
