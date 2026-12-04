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
2. `python -I serve.py --root server --cert localhost.pem --key localhost.key --port 5443`
   (loopback only, no listing, `no-cache` for catalogs; the PEM has the certificate, then its CA).
3. Install 0.90.1 with `setup\deskwerk-<app>-setup-0.90.1-windows-x64.exe` (or the MSI) and start it.

## Scenarios

Copy a catalog over `server\<productId>\pilot\catalog.json`, then *Check for updates* in the app
(or restart it: it checks a few seconds after start).

- `01-optional`: 0.90.2 is offered. Install it: the app closes, the MSI runs, 0.90.2 starts.
- `02-rollback`: an older releaseId: refused, nothing is offered.
- `03-wrong-key`: signed with an untrusted key: refused.
- `04-wrong-hash`: the URL serves the MSI with one byte changed: the download is refused, nothing runs.
- `05-mandatory`: 0.90.3 is required; the dialog has no *Later*.

The client's state and logs: `%LOCALAPPDATA%\Deskwerk\Updates\<productId>\` (trust state,
staging, `last-result.json`, the `msiexec` log).

## Without anyone at the screen

`run-stand.ps1 -App docs|sheets` runs all of the above on a throwaway Windows machine (CI: the
`Scenarios` step after the build, results in the `update-stand-results` artifact). Never on a
person's computer: it trusts a test CA in the machine's root store for the run, installs and
uninstalls the app and deletes the client's state.

It drives the installed app with `--deskwerk-update-selftest <report.json> check|download|install`
(test builds only, `src/selftest.rs`): the same check, download and hand-over to the helper as the
dialog, with every status in the report. The version the helper starts confirms and exits without a
window, and the next run reports the helper's result. On top of the five catalogs it installs the
first version with its Setup.exe (`/quiet`), updates over it and uninstalls. `summary.txt` lists
every check; the exit code is the number of failed ones.
