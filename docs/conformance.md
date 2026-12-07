# FDC3 conformance

Qordia runs the FINOS FDC3 3.0 conformance suite against the real runtime, in real windows. The
suite is `toolbox/fdc3-conformance` of the [FDC3 repository](https://github.com/finos/FDC3) at
tag `v3.0` (commit `ddb820e`). Its tests are written in Mocha, and its mock apps are ordinary
FDC3 web apps.

## Results

Last run: 7 December 2026, on Windows 11 with WebView2.

| Tests | Passed | Failed | Not run |
|---|---|---|---|
| Automatic, the suite's "All" pack: 16 basic and 116 advanced tests | 132 | 0 | 0 |
| Manual, answered in the intent resolver module | 4 | 0 | 0 |
| Manual, answered in the dock's channel picker | 1 | 0 | 0 |

The manual tests are those a person must answer:

- The four `ResolveAmbiguous*` tests raise an intent that several apps handle. A user picks one
  in the window of the desk's intent resolver module. The harness picks the first choice offered,
  as a user might.
- `ChannelChangedEvent` listens for eight seconds while the user changes the app's user
  channel. The harness changes it a few times a second in the window of the desk's dock module, by
  pressing the swatches of the app's window, as a user would.

The conformance app runs one pack per load, so the harness reloads it before each manual test and
waits until it has joined the desktop agent. Each manual test adds its test only once
`getAgent()` resolves, inside an async `describe` that mocha does not wait for, so a pack run
sooner has no tests.

## Running it

```sh
pnpm conformance
```

It runs on Windows only for now, because it drives the windows through WebView2's DevTools
protocol, which WKWebView on macOS does not offer. It needs git, Node.js and Rust, and takes
about ten minutes. Close any running Qordia runtime first: the runtime is single-instance. Use a
normal terminal, not an administrator's, where WebView2 ignores the DevTools port it is given.

`tools/conformance/run.mjs` builds the runtime as CI does, then fetches and builds the suite
under `target/conformance`. It serves the suite on localhost and starts the runtime on a desk
made from the suite's own app directory. Only two things change in that directory: the apps'
URLs point at the local server, and `MockAppId`, which has no `title`, takes its `name`. Nothing
in the tests or the mock apps changes. The run fails unless all 137 tests run and pass. The
results are saved in `target/conformance/report.json`, and the runtime's log in
`target/conformance/runtime.log`.

CI runs it on the Windows runner after the other checks.

## What the suite found

The first full run, of the FDC3 2.2 suite, failed four tests. A mock app opened with `fdc3.open`
missed a broadcast sent just after its opener heard it had opened, because it had not yet added its
listeners. Its window stayed open, and three later `findIntent` tests counted it. The preload had
joined the desktop agent before the app's scripts ran; it now joins once the page's DOM has loaded,
as ADR 0003 explains.

When two windows of the same app handle an intent, the resolver module tells them apart by their
number among the app's windows, their user channel and whether one is in use.
