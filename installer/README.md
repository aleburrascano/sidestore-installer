# sidestore-installer

One command that puts our SideStore build on an iPhone. It replaces the iloader step of `onboard/onboard.sh`.

```sh
sidestore-installer          # install on the one iPhone plugged in by USB
sidestore-installer check    # no iPhone needed: does Apple accept our anisette server?
```

## What it does

1. Finds exactly one iPhone through usbmuxd. If it is not paired, pairs it: unlock the phone, tap **Trust**, type the passcode (it waits 180 s).
2. Downloads our SideStore IPA, pinned to one release and SHA-256 (`src/release.rs`), and refuses a file with the wrong checksum. The file is cached; a rerun does not download again.
3. Asks for the sideloading Apple ID email, the password (hidden) and the 2FA code. Use a code from a trusted Apple device. Apple refuses SMS codes to our Windows-identity anisette server; the installer says so if that happens.
4. Signs SideStore with that Apple ID through [isideload](https://github.com/nab138/isideload) and installs it. Our anisette server (`https://anisette.altune.app`, override with `SIDESTORE_ANISETTE_URL`) is used with its own identity, as the server needs.
5. Puts the pairing file into SideStore (`ALTPairingFile.mobiledevicepairing` and `PairingFile_Lockdown.plist`).
6. Tries to trust the developer certificate. If the phone refuses, it prints the manual steps.
7. If Developer Mode is off, makes its switch appear in Settings. It cannot turn it on for you.
8. Prints the steps left on the phone.

Safe to rerun at any point. The Apple ID password is never written to disk and never logged.

## What it keeps

So that a rerun reuses the same signing certificate instead of using up the free Apple ID's few certificate slots, it keeps two things in one private folder (mode 700 on Linux and macOS):

- the anisette machine identity for our server (`ani_state`), and
- the development certificate's private key for that Apple ID (a folder named by a hash of the email, with a `key` file).

| OS | Folder |
|---|---|
| Linux | `~/.local/share/sidestore-installer` (or `$XDG_DATA_HOME/sidestore-installer`) |
| macOS | `~/Library/Application Support/sidestore-installer` |
| Windows | `%APPDATA%\sidestore-installer` |

The downloaded IPA is cached separately in the user cache folder (`~/.cache/sidestore-installer` on Linux). To forget everything, delete both folders. The key only signs apps for that free Apple ID; deleting it is safe, and the next run makes a new certificate (if the account is full, the installer lists the certificates with their serial numbers and expiry dates, and asks which to revoke and to confirm; apps signed with a revoked certificate stop opening until reinstalled). `check` keeps nothing.

The only hosts it talks to: Apple, our anisette server, and GitHub releases (`github.com` and `githubusercontent.com`).

## Run it

Plug the iPhone in with a data cable and unlock it.

| OS | Before the first run | Run |
|---|---|---|
| Linux | `sudo apt install usbmuxd` (it must be running: `sudo systemctl start usbmuxd`) | `./sidestore-installer` |
| macOS | nothing, usbmuxd is built in | `./sidestore-installer` (if Gatekeeper blocks it: `xattr -d com.apple.quarantine sidestore-installer`) |
| Windows | Install [iTunes](https://apple.co/ms), which provides Apple's USB driver and usbmuxd ([iloader's README](https://github.com/nab138/iloader#readme) says the same) | `sidestore-installer.exe` in a terminal |

Download the binary for your OS from the `installer-*` release. The Linux binaries need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later) and no OpenSSL; they are built on Ubuntu 22.04 and CI fails if they link OpenSSL or anything newer. Build it yourself with `./build.sh build --release` (needs Docker; the binary lands in `target/release/`).

## What stays manual

These need your hands on the phone:

- Tap **Trust** and type the passcode when pairing.
- **Developer Mode**: Settings, Privacy & Security, Developer Mode, On. The phone restarts. The installer only reveals the switch.
- **Trust the certificate** if the installer says it could not: Settings, General, VPN & Device Management.
- Install **LocalDevVPN** from the App Store and connect it.
- Open SideStore and sign in with the same Apple ID.
- Add the Altune source (`https://sidestore.altune.app/apps.json`) in SideStore and install Altune.
- Open the Shortcut link and create the daily automation ([onboard/checklist.md](../onboard/checklist.md)).

## Not done

- The `PairingFile_RemoteRP.plist` that iloader also writes: it needs a separate pairing handshake with the phone, beyond the pair record. SideStore reads the lockdown pair record.
- Wi-Fi debugging is not switched on (iloader does).

## Develop

```sh
./build.sh test
./build.sh clippy -- -D warnings
./build.sh build --release
./build.sh test -- --ignored   # downloads the real pinned IPA
```

`build.sh` runs cargo in `rust:1.100.0-bookworm` through `heavy.sh` when it exists, and gives the files back to your user. To update the pinned SideStore release, change `SIDESTORE_IPA` in `src/release.rs` (and `onboard/onboard.sh` until it is retired).
