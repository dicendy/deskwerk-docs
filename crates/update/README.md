# deskwerk-update

One update mechanism for Deskwerk Docs and Deskwerk Sheets on Windows. It replaces the upstream
`craft-update` (GitHub releases, self-replacing exe): the app reads a signed catalog from the
product's own HTTPS server, downloads the full MSI it offers, checks it and hands it to Windows
Installer. The same crate lives in both repositories under `crates/update`; change both together.

## Protocol

`GET <baseUrl><channel>/catalog.json` (no redirects, 15 s, `Cache-Control: no-cache`) returns an
envelope:

```json
{ "schemaVersion": 1, "keyId": "docs-2026-1", "payloadBase64": "...", "signatureBase64": "..." }
```

The signature is ECDSA P-256 / SHA-256, 64 bytes (r‖s), over the exact payload bytes. The payload
is the manifest:

```json
{
  "schemaVersion": 1, "productId": "pro.winapps.deskwerk.docs", "channel": "stable",
  "releaseId": 12, "publishedAt": "2026-12-01T10:00:00Z", "expiresAt": "2026-12-31T10:00:00Z",
  "packages": [{
    "componentId": "app", "version": "0.16.0", "platform": "windows", "architecture": "x64",
    "format": "msi", "url": "packages/0.16.0/deskwerk-docs-0.16.0-x64.msi",
    "bytes": 31457280, "sha256": "…64 hex…", "minWindowsBuild": 17763,
    "msi": { "upgradeCode": "{78337589-0956-416B-B1C6-FA48562A3C8C}", "productVersion": "0.16.0" },
    "notes": { "en": "…", "ru": "…" }, "mandatory": false
  }]
}
```

The client refuses: an envelope over 512 KiB or payload over 256 KiB, duplicate JSON keys, an
unknown key, a bad signature, another product or channel, `publishedAt` more than 10 minutes
ahead, an expired catalog, a `releaseId` lower than one already accepted from this source
(rollback) and different bytes under an accepted `releaseId`. A package must belong to the
installed MSI family (UpgradeCode and architecture) and be newer than the running version.

Install: the app copies itself to the state folder and starts the copy as a helper
(`--deskwerk-update-apply <dir> --parent <pid>`), then exits. The helper waits for the app,
checks everything again (catalog, trust, package, SHA-256 through a held handle, Authenticode
with revocation and an accepted publisher, the MSI's UpgradeCode, ProductVersion and platform,
exactly one installed product of the family) and runs
`%SystemRoot%\System32\msiexec.exe /i <msi> /passive /norestart /L*v <log>` (`ALLUSERS=1` for
a per-machine install; Windows asks for elevation then). After a successful install it starts
the new version from `InstallDir`, which confirms it has started. The result is shown at the next
start. A mandatory update downloads in the background and installs after a 10 s countdown when
the app is idle; the user can postpone it.

State: `%LOCALAPPDATA%\Deskwerk\Updates\<productId>\` (trust.json, transaction.json,
last-result.json, staging, helper, logs).

## Configuration

Each build embeds its public update configuration from the JSON file named by the
`DESKWERK_UPDATE_CONFIG` environment variable at build time. Without it the app makes no update
checks (developer builds). A release build must not carry a test configuration:
`deskwerk-update-tool verify` and the release workflow check `release_problems()`.

```json
{
  "productId": "pro.winapps.deskwerk.docs",
  "appName": "Deskwerk Docs",
  "exeName": "deskwerk-docs.exe",
  "baseUrl": "https://updates.example.com/pro.winapps.deskwerk.docs/",
  "channel": "stable",
  "minWindowsBuild": 17763,
  "installDirKey": "Software\\DeskwerkDocs",
  "upgradeCodes": { "x64": "{78337589-0956-416B-B1C6-FA48562A3C8C}" },
  "keys": { "docs-2026-1": "-----BEGIN PUBLIC KEY-----\n…\n-----END PUBLIC KEY-----\n" },
  "publishers": [ { "subject": "Publisher Name", "certSha256": "…" } ],
  "test": false
}
```

`"allowUnsigned": true` is for products that ship unsigned MSIs (the signed one is the outer
installer that first installs them): the client then accepts an MSI without an Authenticode
signature, and `publishers` may be empty. What runs is still decided by the signed catalog: the
MSI's size and SHA-256 in it, then its MSI tables. An MSI that does carry a signature must have a
valid one, from one of `publishers` when any are listed. A local test stand sets `"test": true`,
which a release build refuses; only such a build has the windowless
`--deskwerk-update-selftest` mode the automated stand drives (`stand/README.md`).

## Releasing

1. Build and sign the exe, build the MSI, sign the MSI (with a timestamp). Hash after signing.
2. `deskwerk-update-tool manifest --config cfg.json --release-id N --version X.Y.Z --package x64=app.msi=packages/X.Y.Z/app.msi --note en=… --out manifest.json`
3. `deskwerk-update-tool sign --key catalog-key.p8.pem --key-id ID --payload manifest.json --out catalog.json`
   (on the machine that holds the catalog key, never on the update server).
4. `deskwerk-update-tool verify --config cfg.json --catalog catalog.json`
5. Upload the MSI first, then `catalog.json` (served with `Cache-Control: no-cache`). Each
   catalog gets a higher `releaseId`, also when only the expiry is renewed.

`deskwerk-update-tool keygen --private k.p8.pem --public k.pub.pem` makes a catalog key pair;
`deskwerk-update-tool package-info app.msi` shows a package's signer and MSI tables (Windows).
