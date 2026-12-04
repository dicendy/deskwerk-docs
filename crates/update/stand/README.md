# Local update test stand

Checks the whole update path on one Windows machine without a signing certificate: a test app
build that trusts a test catalog key, a loopback HTTPS server, and catalogs for each scenario.

`build-stand.ps1 -App docs|sheets` (CI: the `stand` job of `.github/workflows/update.yml`, run with
`[stand]` in the commit message or by hand) builds three versions (0.90.1, 0.90.2, 0.90.3) with the
configuration in `config.json`: `baseUrl` `https://localhost:5443/<productId>/`, channel `pilot`,
`test: true`, `allowUnsigned: true`. The MSIs and Setup.exe files are unsigned.

## Running it

1. A certificate for `localhost` that the machine trusts (a test root in CurrentUser\Root, removed
   afterwards), its PEM certificate and key for the server.
2. `python local-update-server.py --root server --cert localhost.pem --key localhost.key --port 5443`
   (the server script of the hand-over kit: loopback only, no listing, `no-cache` for catalogs).
3. Install 0.90.1 with `setup\deskwerk-<app>-setup-0.90.1-windows-x64.exe` (or the MSI) and start it.

## Scenarios

Copy a catalog over `server\<productId>\pilot\catalog.json`, then *Check for updates* in the app
(or restart it: it checks a few seconds after start).

- `01-optional`: 0.90.2 is offered. Install it: the app closes, the MSI runs, 0.90.2 starts.
- `02-rollback`: an older releaseId: refused, nothing is offered.
- `03-wrong-key`: signed with an untrusted key: refused.
- `04-wrong-hash`: the URL serves another MSI: the download is refused, nothing runs.
- `05-mandatory`: 0.90.3 is required; the dialog has no *Later*.

The client's state and logs: `%LOCALAPPDATA%\Deskwerk\Updates\<productId>\` (trust state,
staging, `last-result.json`, the `msiexec` log).
