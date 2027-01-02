# Apps

One identity serves all of them. Export it in one and import it in the next.

| | For | Get it |
|---|---|---|
| **Browser** | everything with a current browser | open the address of your server |
| **Native client** | Linux (64-bit Intel or AMD, as new as Ubuntu 24.04), Windows (64-bit Intel or AMD) | [GitHub releases](https://github.com/Hjiaky/schatter/releases), or from your server |
| **Desktop app** | Linux, Windows | from your server, if whoever runs it offers it |
| **Android** | Android 8 and later | no release yet; [build it yourself](https://github.com/Hjiaky/schatter/blob/main/android/README.md) |

There is no app for iPhones and no package for macOS. Both can use the browser.

**What a server offers** is under Settings → About.

- The **native client** is written in Rust and has no browser inside. It does nearly everything the web client does. It is new and has hardly been used on Windows desktops yet.
- The **desktop app** is the web client in a window of its own, with a tray icon and keys that work while another program is in front.
- The **Android app** has no games and cannot share its own screen or camera. It is new and has been tested without a phone only.

## Safer than the browser

In a browser the program comes from the server each time, so you trust whoever runs it with your identity. The apps carry their own program and load no code from servers.

## Updates

The AppImage and what the Windows installer put there update themselves when you press **Update**. They learn of a new version from a server you are on, if it offers one, and take only packages signed with the Schatter release key. Anything else (deb, rpm, tarball, the program alone) you replace yourself. Windows warns about the installers, because they carry no Windows certificate.

To check a download against the `SHA256SUMS` beside it:

```bash
sha256sum -c --ignore-missing SHA256SUMS
```

This shows a broken download, not a replaced one. `gh attestation verify FILE --repo Hjiaky/schatter` says that GitHub built the file from this repository.

## The AppImage of the desktop app does not start

Ubuntu 24.04 and later forbid what Electron's sandbox needs. Allow it for this one program with an AppArmor profile, or set `kernel.apparmor_restrict_unprivileged_userns=0`. The app does not turn its sandbox off.
