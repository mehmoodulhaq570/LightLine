# Security policy

## Supported versions

Security fixes go into the latest release only. Update to it before reporting, if you can.

## Reporting a vulnerability

Please don't open a public issue. Report it privately instead:

1. Open the repository's **Security** tab.
2. Choose **Report a vulnerability**.
3. Describe the problem, the LightLine version, and the steps to reproduce it.

## What happens next

- You get a reply within a week.
- Once the problem is confirmed, the fix ships in the next release.
- If you want, you are credited in the changelog and the release notes.

## In scope

- Running external programs: language servers, formatters, debug adapters, the language runners, and `git`.
- Extension installs from the Zed registry and LightLine's own extension list.
- Downloaded tools (Pyright and the spell checkers), which are checked against a pinned SHA-256.
- The AI Assistant's project tools: which files it can read, and the edits it proposes.
- API keys, which are kept in Windows Credential Manager.
- Opening crafted files: text, Markdown, images and session data.

Bugs in the programs LightLine starts (for example a language server) belong to those projects. Report them there.
