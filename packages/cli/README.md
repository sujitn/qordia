# @qordia/cli

The `qordia` command. For now it makes the keys and signatures of signed desks; `dev`, `add`,
`build`, `package` and `doctor` come in M8. It needs only Node.js 22 or later.

```sh
npx @qordia/cli manifest keygen key.pem
npx @qordia/cli manifest sign --key key.pem --for https://desks.acme.example/trading/ qordia.json
```

`keygen` writes a new key to `key.pem` and prints the line to add to the `ManifestSigningKeys`
policy. Keep `key.pem` out of any repository. `sign` writes `qordia.json.jws`, to serve beside the
manifest. See [signed desks](../../docs/policy.md#signed-desks).
