# Releasing GlyphCraft

GlyphCraft is packaged with the scripts in `packaging/`, which follow those of FontCraft, a sibling
app. They are made for the Craft suite's shared release workflow
(`.github/workflows/release.yml` in `storytold/craft-common-actions`), which builds every package,
signs it and collects the files in a **draft** GitHub release. Nobody sees a draft
until a maintainer publishes it.

**State: prepared, no release made.** `.github/workflows/release.yml` calls the shared workflow and has
never run. It does nothing outside the `storytold` organisation: there its one job runs, elsewhere it is
skipped. Don't start it before this repository is there and the signing keys below exist.
The Linux x86_64 packages were built and tried (see "Tried"); the others have not been built (see "Not
tried yet").

## What gets built

| Platform | Files | Script |
|---|---|---|
| macOS 11+ (universal) | `glyphcraft-<version>-macos-universal.dmg`, `glyphcraft-cli-<version>-macos-universal.zip` | `packaging/macos/package.sh`, checked by `verify.sh` |
| Windows 10+ (x64, arm64) | `.msi`, `-portable.zip` | `packaging/windows/package.ps1` |
| Linux (x86_64, aarch64), glibc 2.35+ | `.AppImage` with `.zsync`, `.deb`, `.rpm`, `.tar.gz` | `packaging/linux/package.sh` |
| Linux Flatpak | `.flatpak`, from the `.tar.gz` | `packaging/linux/flatpak-bundle.sh` |
| FreeBSD (x86_64, aarch64) | `.tar.gz`, and a `.pkg` the shared workflow makes from it | `packaging/freebsd/package.sh` |

The scripts write to `dist/release/` (`DIST` changes that). Not built: web, Arch Linux, Linux riscv64.
Windows x86 is not in a release either: the shared workflow has no job for it. On a Windows machine,
`package.ps1 -Arch x86` makes one.

**The command line** ships with the app on Windows, Linux and FreeBSD: `glyphcraft-cli` sits beside
`glyphcraft`. On macOS it is in the app too (`GlyphCraft.app/Contents/MacOS/glyphcraft-cli`), where agent programs start it and
where it finds the app, and a download of its own for the terminal. The AppImage runs it with `--cli` as the first argument, or through a link named
`glyphcraft-cli`; the Flatpak with
`flatpak run --command=glyphcraft-cli ai.storyteller.glyphcraft`. The Windows installer does not
change `PATH`.

## The application id

`ai.storyteller.glyphcraft`, proposed and not cleared. `packaging/env.sh` holds it, and

```sh
packaging/set-app-id.sh NEW_ID   # reverse DNS: lowercase letters, digits and dots
```

changes it everywhere: file names, packaging, the window's id and the docs. The publisher's own id,
`ai.storyteller` in the AppStream metadata, stays. Do it before the first release. Afterwards a new id orphans what the old one registered.

## The version

One place: `[workspace.package] version` in the root `Cargo.toml`. After a change, run
`cargo update -w --offline` and commit `Cargo.lock` with it. The shared workflow takes `1.2.3` or
`1.2.3-alpha.1`, without build metadata (`+…`); a version with a suffix is marked as a pre-release.
Its `version` input needs a `cargo xtask version set` command, which this repository does not have:
leave it empty.

| Version | deb, rpm | MSI | macOS |
|---|---|---|---|
| `0.1.0-alpha.1` | `0.1.0~alpha.1`, older than `0.1.0` | `0.1.0` | `0.1.0`; the full version is under `GlyphCraftVersion` in `Info.plist` |

Windows Installer sees every pre-release of one version as the same version. The installer allows
that, so each replaces the one before it, and also a newer one.

## Signing

A script started without keys builds an unsigned package and warns. The shared workflow is stricter: on
`release` its macOS and Windows jobs stop when one of their secrets is empty, and then there is no draft.
Only `LINUX_SIGNING_KEY` may be missing there.
They stop before they build. The Linux, Flatpak and FreeBSD jobs run beside them and finish, so their
packages stay as artifacts of that workflow run, not in a release.

| Package | Secrets | What the script makes without them |
|---|---|---|
| macOS | `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `KEYCHAIN_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | signed ad hoc, not notarized: other Macs refuse to open it |
| Windows | `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_CERT_PROFILE` | unsigned: SmartScreen warns |
| Linux and `SHA256SUMS.txt` | `LINUX_SIGNING_KEY`, an ASCII-armoured OpenPGP secret key without a passphrase | unsigned |

The shared workflow reads them from a GitHub environment named `release`. Restrict that environment to
the branch `release`, so that no other branch can sign, and keep the secrets nowhere else: as secrets of
the repository or the organisation they would reach dry runs too, which would then sign the Windows packages. Its macOS job runs on `macos-15-xlarge`, a paid
runner, unless its input `macos-runner` names another.

## Making a release

This needs the repository in `storytold`, the secrets above and a branch named `release`.

1. Set the version on `master`.
2. Fast-forward `release` to `master` and push it. The shared workflow makes a draft only from that
   branch.
3. Wait for the draft `GlyphCraft v<version>`. Read the run's warnings: without
   `LINUX_SIGNING_KEY` the Linux packages are not signed.
4. Install one package per platform and go through the list below.
5. Publish the draft by hand. That creates the tag.

- **A second push before publishing** rebuilds the draft and replaces its files.
- **After publishing**, the shared workflow refuses that version. Raise it first.
- **Started by hand on another branch**, the workflow is a dry run: everything but macOS is built, nothing
  is signed (see Signing) and no draft is made.
- **No run publishes.** `publish` is `false`, and no container image is pushed as long as
  `packaging/linux/flatpak-oci.sh` does not exist. If you add that script, also set
  `stage-flatpak-oci: true`: without it, the image goes out before the draft is published.

## Installing, updating, removing

- **Settings and fonts stay** when GlyphCraft is updated or removed. The packages hold no user files.
  Settings are in `~/Library/Application Support/GlyphCraft` (macOS), `%APPDATA%\GlyphCraft` (Windows)
  and `~/.config/glyphcraft` (Linux, FreeBSD); in the Flatpak, in
  `~/.var/app/ai.storyteller.glyphcraft/config/glyphcraft`.
- **File types.** `.glyphcraft` and `.glyphcraftproject` belong to GlyphCraft. Other font formats are
  offered under Open With and no default is written for them: rank `Alternate` on macOS,
  `OpenWithProgids` on Windows, a `MimeType` entry on Linux. A Linux desktop without a default for a
  format may pick any app that lists it.
- **On Windows, `glyphcraft.exe` prints nothing in a terminal**, `--version` and `--help` included. A start that
  fails shows a message box. `glyphcraft-cli` prints as usual.
- **`glyphcraft://` links** are not registered. The app takes one on its command line.
- **The Windows portable zip** uses the same settings folder as the installed app, unless
  `GLYPHCRAFT_SETTINGS_DIR` names another.
- **The Flatpak can read and write the home folder.** A designspace file names UFO folders beside it,
  which the file-chooser portal does not grant.

## Licences

Every package carries `LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE-W3C.txt`, `NOTICE` and
`THIRD-PARTY-LICENSES.txt`. The last is written while packaging by the crate `packaging/licenses`: it
lists every Cargo package compiled into the programs, from `Cargo.lock`, with its licence and notice texts,
those of the bundled fonts included. The program finds a document by its name or by the words of a licence
in it, and reads the `<copyright>` elements of XML files. Two folders in `packaging/licenses` add to that:

- `texts/`: licences of packages that are published without them. A package that has none there either gives a
  warning, and one that declares no licence either stops the packaging.
- `additions/`: texts that stand only in the comments of a package's source.

Known not to be in the list:

- the Rust standard library (MIT or Apache-2.0)
- names of copyright holders that stand only in source comments, in packages whose licence text is in the list
  (for example `ring`, `moxcms` and `kurbo`)

The licences of the interface faces that a release embeds from craft-fonts are in `crates/ui/licenses` and
`crates/shell/licenses`, and the list has them in every build, also in one without the faces.

## Fonts and translations from other repositories

A release embeds interface faces from craft-fonts and shared texts from craft-i18n
([`development.md`](development.md#languages-of-the-interface)). The shared workflow checks both out and
stops when one is missing. The commits are in:

- `craft-i18n.rev`, which the shared workflow reads
- `craft-fonts.rev`, and again as `craft-fonts-ref` in `.github/workflows/release.yml`: change both together;
  a test in `packaging/licenses` fails when they differ

A package made by hand has neither unless `CRAFT_FONTS_DIR` and `CRAFT_I18N_DIR` name the checkouts. It then
is written in craft's own face and shows the shared texts in English.
The fonts for every script are taken along only when `GLYPHCRAFT_FONTS` names the folder `cargo fonts` made
([`development.md`](development.md#fonts-for-every-script)); the release workflow doesn't set it yet. Without them the app leaves every
script but Latin, Greek and Cyrillic to the system's fonts.
`CRAFT_FONTS_REQUIRED=1` and `CRAFT_I18N_REQUIRED=1` make a missing checkout an error. Every build needs a C++
compiler, which cuts the faces and leaves nothing in the program.

## Checking the scripts

`packaging/lint.sh` checks the shell scripts, the XML and property lists, the desktop entry, the
AppStream metadata, the id and, with `actionlint`, the workflow, without a build. It names the tools it did not find.

## Tried

On Linux x86_64, in containers, with packages built on Ubuntu 26.04:

- `packaging/linux/package.sh` makes the `.deb`, `.rpm`, `.tar.gz`, `.AppImage` and `.zsync`.
- On a bare Ubuntu 26.04 the `.deb` and on a bare Fedora 45 the `.rpm` install, and the app starts on X11. Every
  library it loaded came with the package. It was not started on Wayland.
- The `.deb` replaces an older version. Removing the `.deb` or the `.rpm` leaves the settings, and no file type of the
  `.deb` stays registered.
- The app opens a `.glyphcraft` file from the `.deb`, the `.rpm`, the `.tar.gz` and the `.AppImage`. The command line runs from
  each, in the `.AppImage` through `--cli` and through a link.
- Each file type is recognised by its name. A `.ttf` keeps another default app; without one GlyphCraft opens it.

These packages need the glibc of Ubuntu 26.04. That those of the shared workflow, built on Ubuntu 22.04, start with
glibc 2.35 is not shown by this.

## Not tried yet

Each needs the platform. Do them on the first draft.

| Claim | Test |
|---|---|
| macOS: the image is signed, notarized and stapled | `packaging/macos/verify.sh` ends with "verified: signed (Developer ID, hardened runtime), notarized" |
| macOS: the app opens on another Mac | Download the `.dmg` with a browser, drag the app to Applications, open it: no message about an unknown developer |
| macOS: a double-click opens a document | With GlyphCraft closed, double-click a `.glyphcraft` file: it opens with that font. Again with GlyphCraft running: the font opens in the same window |
| macOS: Quit from the Dock asks about unsaved work | Change a font, right-click the Dock icon, choose Quit: the question appears; Cancel keeps the window |
| macOS: fonts keep their default app | Double-click a `.ttf`: Font Book opens, and GlyphCraft is under Open With |
| macOS: the disk image's window | Open the `.dmg`: the ibis on the left, the app and Applications beside the arrow |
| macOS: the command line runs | Unzip it, run `./glyphcraft-cli --version`; run `/Applications/GlyphCraft.app/Contents/MacOS/glyphcraft-cli --version` |
| Windows: no console window | Start GlyphCraft from the Start menu: one window opens |
| Windows: the installer | `packaging/windows/test-msi.ps1 <msi>` prints "ok MSI"; then install, start, uninstall: `%APPDATA%\GlyphCraft` is still there |
| Windows: an update replaces the old version | Install one `.msi`, then the next: Installed apps lists GlyphCraft once |
| Windows: file types | Double-click a `.glyphcraft` file: GlyphCraft opens it. Double-click a `.ttf`: the font viewer opens |
| Windows: signatures | `Get-AuthenticodeSignature` says `Valid` for the `.msi`, `glyphcraft.exe` and `glyphcraft-cli.exe` |
| Windows arm64 | Install it on such a machine and start it |
| Windows: a start that fails says why | In a terminal, run `glyphcraft.exe --control x`: a message box names the wrong port |
| macOS: a double-click without the Start Window | Turn "Show window on startup" off, quit, double-click a `.glyphcraft` file. Expected from the code: the font opens beside an empty new one |
| Linux: glibc 2.35 | Install the `.deb` of the draft on Ubuntu 22.04 and start GlyphCraft |
| Linux: Wayland, a real graphics card | Start GlyphCraft in such a session: the window opens and its icon shows in the dock |
| Linux: openSUSE | `sudo zypper install` the `.rpm` and start GlyphCraft |
| Flatpak | Install the bundle, open a designspace file in the home folder: its UFO sources load |
| Linux aarch64, FreeBSD | Unpack the `.tar.gz`, run `bin/glyphcraft-cli --version` and `bin/glyphcraft` |
| FreeBSD `.pkg` | `pkg add` it on a machine with a desktop and start GlyphCraft. Libraries loaded only at run time are not declared; the shared workflow takes them from `packaging/freebsd/runtime-deps`, which does not exist yet |
