# Branch installer packages

Pushes to `release/**` run [Branch Packages](../.github/workflows/branch-packages.yml)
and the independent [Windows Probe](../.github/workflows/windows-probe.yml).
The package jobs require full reusable CI and a successful push/manual Windows
Probe for the same commit in this repository. The bounded gate waits for that
separate run; pending, failed, foreign and PR merge-ref results cannot pass.
Branch Packages owns the full CI call for release-branch pushes; a second outer
CI run is not queued. Main and pull requests retain their existing CI triggers.

Download the `branch-packages-darwin-aarch64-<commit>` or
`branch-packages-windows-x86_64-<commit>` artifact from the successful run.
Artifacts are retained for 30 days and contain:

- A macOS Apple Silicon DMG or Windows x64 NSIS installer.
- `build-provenance.json` recording version, full source SHA, size and SHA-256.
- `SHA256SUMS.txt` and a short package description.

The Windows job also uploads
`assistant-parity-driver-windows-x86_64-<commit>`. This separate developer artifact
contains `assistant_host-parity.exe`, its SHA-256, `driver-provenance.json` and a
README. Cargo identifies exactly one release integration-test executable, and
its build-script output must report the expected `OFOX_BUILD_SOURCE_SHA` and
`OFOX_BUILD_SOURCE_CLEAN=true`. Compilation precedes the untracked installer
output files; the driver artifact is assembled outside the checkout. No model
test runs while producing it.

The driver requires the same clean Git checkout and locked JavaScript dependency
preparation on a native Windows 10/11 client. The bundled Node runs the strict
controller; the client does not need Rust/MSVC. This is a developer Host test,
separate from the offline probe and installed-app UI acceptance. See the
[client instructions](document-engine-client-acceptance.md).

The existing version metadata is retained. Preview installers use the normal
application identifier and user data. macOS packages use an ad-hoc signature
without Apple notarization; Windows packages are unsigned. Operating systems may
require explicit approval when opening these test packages.
The macOS build requests both `app,dmg`, retaining the app for signature
verification. Tauri removes that intermediate app after a DMG-only build.

This workflow has read-only repository permission, no release environment or
release secrets, and no publishing step. It creates no tags or GitHub Releases
and does not change the production download catalog. Official signed/notarized
distribution remains in the separate Release workflow. Native Windows agent/UI
acceptance is distinct from the automated Windows checks and installer build.

## Desktop runtime

The desktop app uses Tauri 2.12.5. Compare security advisories against the
Rust package named `tauri` in `src-tauri/Cargo.lock`. The JavaScript CLI has
its own version. When updating the runtime, review the dependency changes,
update the exact requirement in `src-tauri/Cargo.toml`, regenerate the lockfile
and update this section together. CI and packaging run with `--locked`.

The `verify_*` tools are Cargo examples. Build a probe explicitly with
`cargo build --locked --manifest-path src-tauri/Cargo.toml --example verify_document_engine`.
Only the desktop executable belongs in the app's `Contents/MacOS` directory.

## Isolated Windows Authenticode verification

The Windows Probe verifies a fixture with a short-lived self-signed certificate.
For an NSIS installer, dispatch Branch Packages for the tested branch with
`verify_windows_authenticode=true`. The runner signs a temporary copy, verifies
it using trust added only to that runner, and rejects an altered copy. The test
removes its certificate and temporary files. The normal preview installer stays
unsigned and no test certificate or signed test installer is published.

## Authenticated desktop updates

The in-app check authenticates `latest.signed.json` with an Ed25519 public key
compiled into release builds. This envelope signs the exact bytes of
`latest.json`, including the SHA-256 of each verified installer. The app
downloads and verifies the selected installer before saving it through a native
dialog. The OS receives the appropriate Internet-download metadata on Windows
and macOS. Installation remains a separate user action.

Provision `OFOX_UPDATE_PUBLIC_KEY` as a release environment variable using the
base64-encoded raw Ed25519 public key, and provision its PKCS#8 PEM private key
as the `OFOX_UPDATE_PRIVATE_KEY` release environment secret. Store the private
key with the release owners outside the repository. A production release
requires the public pin at build time and rejects a mismatched private key
before uploading artifacts. Release publishes both the signed envelope and the
legacy download catalog for existing clients. Keep the same trusted pin across
upgrades. A key rotation requires a migration for installed clients.

The local package helper still builds and notarizes a macOS DMG. The Release
workflow owns publishing to R2. Unsigned branch builds without an update pin
report that the secure update channel is unavailable. Windows public-trust
signing will require an approved SignPath configuration and verified release
credentials.
