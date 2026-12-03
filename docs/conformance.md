# FDC3 conformance

Qordia runs the FINOS FDC3 2.2 conformance suite against the real runtime, in real windows. The
suite is `toolbox/fdc3-conformance` of the [FDC3 repository](https://github.com/finos/FDC3) at
tag `v2.2.3` (commit `0d71e7f`). Its tests are written in Mocha, and its mock apps are ordinary
FDC3 web apps.

## Results

Last run: 2 December 2026, on Windows 11 with WebView2.

| Tests | Passed | Failed | Not run |
|---|---|---|---|
| Automatic, the suite's "All" pack: 10 basic and 73 advanced tests | 83 | 0 | 0 |
| Manual, answered in the resolver window | 4 | 0 | 0 |
| Manual, answered in a channel selector | 0 | 0 | 1 |

The manual tests are those a person must answer:

- The four `ResolveAmbiguous*` tests raise an intent that several apps handle. A user picks one
  in the runtime's resolver window. The harness picks the first app offered, as a user might.
- `ChannelChangedEvent` waits for the user to change the window's user channel in a channel
  selector. Qordia has no channel selector yet; the dock brings one in M6. Until then this test
  is not run.

## Running it

```sh
pnpm conformance
```

It runs on Windows only for now, because it drives the windows through WebView2's DevTools
protocol, which WKWebView on macOS does not offer. It needs git, Node.js and Rust, and takes
about six minutes. Close any running Qordia runtime first: the runtime is single-instance. Use a
normal terminal, not an administrator's, where WebView2 ignores the DevTools port it is given.

`tools/conformance/run.mjs` builds the runtime as CI does, then fetches and builds the suite
under `target/conformance`. It serves the suite on localhost and starts the runtime on a desk
made from the suite's own app directory. Only two things change in that directory: the apps'
URLs point at the local server, and `MockAppId`, which has no `title`, takes its `name`. Nothing
in the tests or the mock apps changes. The run fails unless all 87 tests run and pass. The
results are saved in `target/conformance/report.json`, and the runtime's log in
`target/conformance/runtime.log`.

CI runs it on the Windows runner after the other checks.

## What the suite found

The first full run failed four tests. A mock app opened with `fdc3.open` missed a broadcast
sent just after its opener heard it had opened, because it had not yet added its listeners.
Its window stayed open, and three later `findIntent` tests counted it. The preload had joined
the desktop agent before the app's scripts ran; it now joins once the page's DOM has loaded, as
ADR 0003 explains. The three full runs since, on one machine, have all passed.

One finding is left for the resolver module in M6: when two windows of the same app handle an
intent, the resolver lists both under the same name, so the user cannot tell them apart.
