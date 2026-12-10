# Signing the Windows installer with SignPath (free)

> **Status:** the application to SignPath Foundation was declined in December 2026, so releases
> are not signed. The workflow steps stay in place in case signing is set up later.

Without a signature, Windows SmartScreen warns "Windows protected your PC" when the installer is
opened. [SignPath Foundation](https://signpath.org) signs open-source projects for free with its
own certificate. The release workflow (`.github/workflows/release.yml`) already has the steps:
until they are configured, packages are built unsigned as before.

## 1. Apply

1. Fill in the application at <https://signpath.org/apply> with the repository
   `drnagel/rustream-player`. Main requirements:
   - an OSI-approved open-source license (MIT, already met);
   - the project already released and maintained (releases since 0.1.0);
   - binaries built in CI from the repository's code (already the case);
   - a public code signing policy in the README (see step 3);
   - a GitHub account with two-factor authentication.
2. Wait for approval: SignPath creates the organization and the project.

## 2. Set up the project in SignPath

- **Project slug:** `rustream-player`.
- **Signing policy:** `release-signing` (with the SignPath Foundation certificate).
- **Artifact configuration** with slug `exe`, which signs every `.exe` in the zip uploaded by GitHub:

  ```xml
  <?xml version="1.0" encoding="utf-8"?>
  <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
    <zip-file>
      <pe-file path="*.exe">
        <authenticode-sign />
      </pe-file>
    </zip-file>
  </artifact-configuration>
  ```

- Add the repository as a **Trusted Build System** (GitHub.com) and create a CI user with an
  **API token**.

## 3. Code signing policy in the README

SignPath requires a "Code signing policy" section (linked from the top of the README) with the
SignPath line, the team roles and a privacy statement. It is already in the README, and the
release notes (`packaging/RELEASE_NOTES.md`) link to it from the download page. The privacy
statement points to the README's Privacy section instead of SignPath's standard sentence,
because Rustream checks GitHub for updates by default (it can be turned off).

## 4. Turn it on in GitHub

In the repository's **Settings > Secrets and variables > Actions**:

| Type | Name | Value |
|---|---|---|
| Secret | `SIGNPATH_API_TOKEN` | the CI user's token |
| Variable | `SIGNPATH_ORGANIZATION_ID` | the organization ID in SignPath |
| Variable (optional) | `SIGNPATH_PROJECT_SLUG` | if it isn't `rustream-player` |
| Variable (optional) | `SIGNPATH_POLICY_SLUG` | if it isn't `release-signing` |
| Variable (optional) | `SIGNPATH_ARTIFACT_CONFIG` | if it isn't `exe` |

With `SIGNPATH_ORGANIZATION_ID` set, the next tag signs `rustream-player.exe` (before the zip and
the installer are built) and then the installer. Each signing request may need manual approval
in SignPath, depending on the policy.
