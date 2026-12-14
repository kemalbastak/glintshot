# Security policy

## Reporting a problem

Please report a security problem privately. Do not open a public issue, pull request or discussion
for it.

Use the private vulnerability reporting of the repository (the Security tab, then "Report a
vulnerability"), or contact the maintainer directly through the address on their profile.

Please include what you did, what you expected, what happened, the Glintshot version and your macOS or
Windows version. Do not attach screenshots or copied text that show private content.

You can expect a first answer within a week. A fix is released as soon as it is tested, and you are
credited in the release notes if you wish.

## What is in scope

- Anything that lets another program or web page read a capture, a saved file, the clipboard history or the
  log files. The history is in the folder `history` of the data folder, see "What stays on your disk" in
  `README.md`.
- Anything that makes the app open a network connection other than the update check described in the
  Privacy section of `README.md`. Glintshot only contacts GitHub to check for updates; you can turn this
  off. The hosts of a real check are not recorded yet (`M3-NETWORK` in `docs/performance.md`), so the
  documents say "GitHub release hosts".
- A way to make the app accept an update that is not signed with the release key, or an older version.
- A way to run commands from the app's pages that the capability files do not allow.

## Supported versions

Only the latest version is supported.
