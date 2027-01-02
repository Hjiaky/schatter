# Releasing the apps

## The release key

The desktop app (`desktop/`) is released as an AppImage and a Windows
installer. It and the native client (`native/`) update themselves only to
packages signed with the release key, one key for both. Make that key once, on a computer you trust, before the first release:

```bash
node desktop/sign.mjs keygen schatter-release.pem
```

Commit the line it prints as `RELEASE_KEY` in `desktop/update.js` and in
`native/src/offer.rs`: until then no app updates itself, and the release
workflow refuses to build. Keep
`schatter-release.pem` out of the repository and keep a copy of it: without it
no installed app can be updated, and whoever has it can hand every user a
program. Either store its text as the repository secret `SCHATTER_RELEASE_KEY`,
and the workflow signs whatever it built, so everyone who can push to the
repository, and every package the build uses, is trusted with it; or keep it
offline (safer), download the packages of a release you know to be
yours, sign them, and add the `.sig` files to the release:

```bash
SCHATTER_RELEASE_KEY_FILE=schatter-release.pem node desktop/sign.mjs sign Schatter-*.AppImage Schatter-*-setup.exe
```

The key can also live on a hardware token that holds an Ed25519 key for
OpenPGP (a Nitrokey 3 or Start, a YubiKey from firmware 5.2.3). No
`schatter-release.pem` exists then. Put an Ed25519 *authentication* key on it
(`gpg --card-edit`, `admin`, `key-attr` with Curve 25519, `generate`), write
`enable-ssh-support` into `~/.gnupg/gpg-agent.conf`, and let the agent show it:

```bash
export SSH_AUTH_SOCK=$(gpgconf --list-dirs agent-ssh-socket)
```

```bash
node desktop/sign.mjs agent
```

The 64 digits in front of the token's name are the `RELEASE_KEY`. Packages are
then signed with

```bash
node desktop/sign.mjs sign --agent Schatter-*.AppImage Schatter-*-setup.exe
```

The same command signs the native client's AppImage and installer
(`schatter-native-<version>-x86_64.AppImage`,
`schatter-native-<version>-windows-x86_64-setup.exe`), with the token or the
file: it tells the two apps apart by the name of the package.

A key made on the token cannot be copied off it: if the token is lost,
installed apps take no more updates and have to be installed anew. To keep a
copy, make the key with `gpg` on a computer that is offline, back it up, and
move it to the token with `keytocard`.

## Cut a release

1. Bump `version` in `desktop/package.json` and commit.
2. Tag it `v<version>` (it must match, or the workflow fails) and push the tag.

`.github/workflows/release.yml` first runs every check of
`.github/workflows/ci.yml`. Then it builds both packages, runs the app's
checks on Linux, starts the AppImage and the installed Windows app once each,
and publishes `Schatter-<version>.AppImage`, `Schatter-<version>-setup.exe`
and `SHA256SUMS` as a GitHub release. With the key as a secret it adds a `.sig`
for each package. The Windows installer carries no certificate, so Windows
warns about it.

## Verify a download

Run `sha256sum -c --ignore-missing SHA256SUMS`. That shows a
broken download, not a replaced one: the sums lie next to what they sum. While
the repository is public, the release also carries GitHub's build provenance:
`gh attestation verify <file> --repo <owner>/<repo>` says that the file was
built by the workflow from the tagged commit. GitHub does not offer this to a
private repository, so there it is left out.

## How the app updates itself

The app updates itself when its user asks it to: a server that offers a
newer version (below), signed with the release key, is named in a notice with
an Update button. It needs
HTTPS, and on Linux an AppImage in a directory the user may write to.

## Offer the apps from a server

A server offers the app to its users when the two files are in
`data/desktop/` next to its database, under exactly these names. Put the `.sig`
of each beside it: without it browsers still get the download, but no app is
told of the version. A server from before the signatures does not pass them on:
update the server too. The server
reads that directory at start only: restart it after copying new files.

The native client (`native/`) is offered the same way: its workflow
(`native.yml`, on a tag `native-v<version>` that must match
`native/Cargo.toml`) runs its checks, makes
`schatter-native-<version>-x86_64.AppImage` and
`schatter-native-<version>-windows-x86_64-setup.exe`, and publishes them as a
GitHub release with `SHA256SUMS` (and provenance, as above). Sign the two as
above, whether or not the key is a secret of the repository: this workflow
does not. Then put them in the same directory, each with its `.sig`. Only releases (`n.n.n`) are offered, not release candidates.
The release also has a tarball, a deb and an rpm for Linux and the Windows
program alone (`native/README.md` → "Packages"); a server lists none of
those.

With the packages of both there, the web client lets people choose, in the
settings under "About": the Rust client or the app with the web client. With
one of them there, it offers that one.

Distributions that forbid unprivileged user namespaces (Ubuntu 24.04 and
later) may refuse to start the AppImage, because Electron's sandbox needs
them. Allow it for this one program (an AppArmor profile for the AppImage) or
set `kernel.apparmor_restrict_unprivileged_userns=0`; the app does not turn
its sandbox off.
