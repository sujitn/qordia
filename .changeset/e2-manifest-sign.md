---
'@qordia/cli': minor
---

Add `qordia manifest keygen <key.pem>`, which writes a new P-256 signing key and prints the public
key line for the `ManifestSigningKeys` policy, and
`qordia manifest sign --key <key.pem> --for <url> <qordia.json>`, which writes `qordia.json.jws`,
the signature of a desk for the place it loads from. Both need only Node.js.
