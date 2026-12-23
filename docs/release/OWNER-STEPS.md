# Owner steps for the first release

These steps need an account, a decision or a machine that only the project owner has. Nothing in the
repository does them: `pnpm release:check` runs without a key and contacts nothing, and the release
workflow only reads the secrets named below. Do the steps in order; OS-12 is recommended before the first
key is stored. After each step, send back what its last line asks for.

Secrets are stored in the GitHub environment `release` (OS-3), never in a file of the repository.
`pnpm check:secrets` fails when a key, a certificate or a value shaped like one is committed.

## OS-1 Licence

What: decide the licence (MIT, GPL-3.0 or Apache-2.0). Add the `LICENSE` file, set `license` in
`Cargo.toml` (`[workspace.package]`) and in `package.json` to the same SPDX identifier, and add
`license.workspace = true` to `src-tauri/Cargo.toml` so that About shows it.

Why now: without it `node scripts/render-packaging.mjs` refuses to render the winget files ("licence not
decided"), SignPath Foundation does not accept the project, and the release workflow stops in its preflight.

Expected: `node scripts/render-packaging.mjs` renders the three winget files. Send back: the licence.

## OS-2 Bundle identifier and domain

What: decide the bundle identifier before the first public release. `app.glintshot.Glintshot` is the
default. A new one changes the data folder, the preferences file, the winget `PackageIdentifier` and the
paths in the cask `zap` stanza, so change it in `src-tauri/tauri.conf.json` first and run
`pnpm release:check`.

Send back: the identifier, or "keep".

## OS-3 GitHub repository

The repository exists: `https://github.com/kemalbastak/glintshot`, with the remote `origin`. Still open: the
address in the app, the endpoint and the environment.

What: set `REPOSITORY` in `src-tauri/src/links.rs` to `Some("https://github.com/kemalbastak/glintshot")`; the
links in About appear with it. Put the endpoint
`https://github.com/kemalbastak/glintshot/releases/latest/download/latest.json` into `plugins.updater.endpoints`
of `src-tauri/tauri.release.conf.json` (it is empty on purpose: empty means the updater is off). Create the
GitHub environment `release` with a required reviewer before the first run: GitHub creates a missing
environment by itself, without a reviewer. Enable Actions and Dependabot.

A release asks for approval three times: before the preflight, before the macOS signing job and before the
Windows signing job. A dry run uses the environment `release-dry-run`, which stays empty: store no secret there
and none at the level of the repository, where a dry run could read it.

Expected: About shows the three project links, and the environment `release` asks for approval. Send back:
"environment ready".

## OS-4 Updater key pair

What: on your own machine, generate the pair outside the repository:
`pnpm tauri signer generate -w <path-outside-the-repo>`. Paste the public key into `plugins.updater.pubkey` of
`src-tauri/tauri.release.conf.json`. Store the private key and its password as secrets of the environment
`release`: `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Keep an offline backup. A lost
key means installed apps never update again.

Expected: `pnpm check:secrets` still passes (the public key is allowed in the overlay only). Send back:
nothing, never the private key.

## OS-5 Apple signing certificate (optional)

What: join the Apple Developer Program, create a "Developer ID Application" certificate, export it as
`.p12` and encode it with `base64`. Secrets: `APPLE_CERTIFICATE` (the encoded file),
`APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` (the common name of the certificate) and
`APPLE_TEAM_ID`.

Needs: a paid membership and a Mac with Keychain Access. Send back: nothing.

Without OS-5 and OS-6 the release signs the app ad hoc and does not notarize it: macOS blocks it the first time
(see the release notes), and an update asks for the Screen Recording and Accessibility permissions again. With
all names of OS-5 and the names of one way of OS-6 the app is signed and notarized; Apple signing with only some
of its names set stops the release.

## OS-6 Notarization credentials (optional)

What: create an App Store Connect API key for notarization. Secrets: `APPLE_API_ISSUER`, `APPLE_API_KEY`
(the key id) and `APPLE_API_PRIVATE_KEY` (the text of the `.p8` file). Alternative: an app-specific password
as `APPLE_PASSWORD` with `APPLE_ID` and `APPLE_TEAM_ID`.

Expected: the preflight of a release with some of the names of OS-5 and OS-6 names the missing ones. The dry run of OS-9 has no secrets, so
it neither signs nor notarizes. Send back: nothing.

## OS-7 Test on a clean macOS account (optional)

What: install the notarized dmg on a second macOS user account or another Mac, open it from the Finder and
check that Gatekeeper accepts it without a warning about an unidentified developer.

Send back: macOS version and what Gatekeeper showed.

## OS-8 Windows signing (optional)

What: apply to SignPath Foundation (free for open source, needs the licence from OS-1 and the repository) or
set up Azure Trusted Signing. SignPath: secret `SIGNPATH_API_TOKEN` and repository variables
`SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`. Azure: secrets
`AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_TRUSTED_SIGNING_ENDPOINT`,
`AZURE_TRUSTED_SIGNING_ACCOUNT` and `AZURE_TRUSTED_SIGNING_PROFILE`.

Without it the installer ships unsigned and Windows SmartScreen warns on the first start (see the release
notes). With SignPath the program and the installer are signed, not the uninstaller. The default artifact
configuration of the SignPath project must accept a zip file with one `.exe`, because the workflow sends the
program and the installer that way. If both providers are set up, the workflow uses SignPath; a provider with
only some of its names set stops the release.

Send back: which provider.

## OS-9 Push and dry run

What: push the repository and the `main` branch. Run the `release` workflow once as a dry run
(`dry_run: true`) and fix what it reports. Its preflight lists what a release still lacks; in the dry run every
secret is listed, because it can read none.

Needs: `git push` rights. Expected: the dry run ends green, keeps an unsigned dmg and an unsigned installer as
workflow artifacts and publishes nothing.

## OS-10 Tag and release

What: `git tag v0.5.0 && git push origin v0.5.0`. Approve the three jobs of OS-3. Review the draft release:
files, checksums and notes. Publish it.

Needs: permission to create releases. Send back: the release address.

## OS-11 Homebrew tap and winget

What: Homebrew: create the tap repository `homebrew-glintshot`, render the cask with
`node scripts/render-packaging.mjs --version 0.5.0 --owner <owner> --repo <repo> --dmg <dmg> --out <folder>` and
push it. Optional secret for automation: `HOMEBREW_TAP_TOKEN`. winget: render the manifests with `--exe <installer>`,
run `winget validate` on a Windows PC, and open a pull request to `microsoft/winget-pkgs` (or use
`wingetcreate update --submit` with the optional secret `WINGET_PKGS_TOKEN`).

Needs: a GitHub account and a Windows PC for the validation. Send back: the validation output.

## OS-12 Pin the actions (recommended before OS-4)

What: pin every action in `release.yml` by its commit SHA, and review Dependabot pull requests. A signing job
trusts the actions it runs; a tag that moves can reach a key. Do this before the first key is stored.
`actions/download-artifact` and the `actions/upload-artifact` steps with `archive: false` may only use the
commits in `trustedCommits` of `tests/config/helpers/release-rules.ts`; read a newer commit before you list it.

Expected: no `uses:` line with a tag only.

## OS-13 Windows pass and network observation

What: run the Windows manual list of `docs/performance.md` on a Windows PC. Watch the network use of the app
(Little Snitch on macOS, `Get-NetTCPConnection` or the firewall log on Windows) and send the list of hosts so
that README and SECURITY.md name the observed hosts.

Needs: a Windows PC and Little Snitch or an equivalent. Send back: the host list.

## OS-14 Update the PRD

What: update `PRD.md` for the deviations DEV-1, DEV-3 and DEV-4 and for the final licence and bundle
identifier (PRD section 20.12).

Send back: nothing.
