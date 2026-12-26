# Environment Manager

A desktop app for Mac, Windows and Linux that collects the `.env` files from all your projects in one encrypted place. No cloud, no account, no telemetry, and it works offline.

| System | Status |
| --- | --- |
| Mac | Works. [Download it](https://github.com/bhagaskuro/environment-manager/releases), not notarized by Apple |
| Windows | Written, but not yet tried on a real PC. There is no download yet |
| Linux | Planned, after Windows. It doesn't run there yet |

All three share this repository. What follows describes the Mac version. [Windows](#on-windows) has its own section.

Pick the folder where you keep your code. Every project in it shows up with its env files and its GitHub or GitLab address. New clones, new projects and edits are picked up within a second or so, whichever editor you use. If you delete a project or its `.env`, the last saved values stay in the app.

> Early development. The app installs its editor extension for you. It is also on the [VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=bhagaskuro.env-manager-desktop) and [Open VSX](https://open-vsx.org/extension/bhagaskuro/env-manager-desktop). See the [plan](docs/PLAN.md) (in Indonesian), also for what Linux still needs.

## Install it on a Mac

You need macOS 14.5 or later. The same download works on Apple silicon and Intel.

1. Download the `.dmg` from [Releases](https://github.com/bhagaskuro/environment-manager/releases), open it, and drag Environment Manager to Applications.
2. Open Environment Manager. macOS refuses the first time, because Apple hasn't checked this app. That takes a paid developer membership, which this free project doesn't have.
3. If you trust this repository, open System Settings → Privacy & Security, scroll down to Security and choose *Open Anyway*. The button is there for about an hour after step 2. [Apple's explanation](https://support.apple.com/guide/mac-help/open-a-mac-app-from-an-unidentified-developer-mh40616/mac)

After an update you need to do this again, and macOS asks whether the new version may read its key in your Keychain. You can also [build it yourself](#run-it-from-source).

## What it does

- **Restore:** clone a repository whose `.env` was saved before, and the app offers to put the file back. The offer comes from your editor, or from a macOS notification. Files that already exist are never replaced.
- **Editors:** an optional extension for VS Code, Cursor, Antigravity IDE and other editors built on VS Code. It also collects projects you open outside your code folder. Each editor needs your permission once.
- **Open at login:** optional. Env files are only collected while the app runs, so it can start with your Mac, without its window.
- **Exclude:** folders the app should never read, with or without deleting what it saved from them.
- **Delete:** env files and projects that are gone from your disk stay saved until you delete them. A project that comes back is collected again.
- **Lock:** Touch ID or your Mac password opens the app. It locks when you close the window, when the screen locks, and after 5 minutes without use. It asks again by itself as soon as you come back.
- **Search:** finds projects by name, repository or key name. Values aren't searched.
- **Copy:** one value, or a whole env file ready to paste. What you copy leaves the clipboard after a minute, or when you quit. It isn't sent to your other Apple devices, and clipboard managers are asked not to keep it.
- **Production copies:** duplicate an env file, give the copy its own values, then copy all of it or export it as a file, for example for GitHub Actions secrets. A copy is saved only in the app. The original and the project folder stay as they are. Edits you haven't saved yet are kept, encrypted, when you quit.
- **History:** shows which keys were added, changed or removed, with the old values.
- **Missing values:** keys from `.env.example` without a value are listed. Optional ones can be allowed to stay empty.
- **Export:** one project or all of them, as JSON. It asks who you are first. The file is encrypted with a passphrase unless you choose plain text, and the app can turn an encrypted export back into readable JSON.
- **Import:** adds an export to the app, for example on a new Mac. A newer env file replaces an older one, which goes to its history. Env files that are in a project's folder stay as they are, and nothing is written there.

## What is stored

- **Encrypted:** the full contents of every env file, key names included, and up to 100 earlier versions of each file. They use XChaCha20-Poly1305, and the key is kept in the macOS Keychain.
- **Not encrypted:** project names, folder paths, env file names, repository addresses and dates. Usernames and tokens in a git address are removed before it is saved.

The lock guards the window. The app keeps collecting while it is locked, so the encryption key stays in its memory for as long as it runs.

The app never changes an env file in your projects. It only creates missing ones, and only when you say so. The `.env` files in your projects stay plain text, so this is a tidy backup, not protection for the originals.

The extension talks to the app through a socket that only your Mac user can open. It sends folder paths, and gets back file names, dates and the number of values. The values themselves never go through it: the app writes the file. If the app is locked, a restore asks for Touch ID or your password first. An editor's permission covers the whole editor, so other extensions running in it could ask for the same things.

## On Windows

The same app, with the parts of Windows that do the same job:

- **Lock:** Windows Hello, or your Windows password on a PC without it. It locks when you close the window, when Windows locks or another user takes over, and after 5 minutes without use.
- **Closing the window:** the app keeps collecting, and its icon in the corner of the taskbar opens it again. *Quit* is in that icon's menu.
- **Encryption key:** in the Windows Credential Manager. Other users of the PC can't read it, but any program that you run can. On a Mac, other programs have to ask first.
- **Restored files and exports:** only your account and Windows itself can open them. A drive that has no permissions, like most USB sticks, can't do that.
- **Editors:** the extension uses a named pipe that only your account can open, with a new name each time the app starts.
- **Clipboard:** what you copy stays out of the clipboard history and isn't sent to your other devices.
- **The window** is drawn by Microsoft Edge WebView2, which is part of Windows 11 and most Windows 10 PCs. If it is missing, the installer downloads it from Microsoft.

## Run it from source

You need Node.js and [Rust](https://rustup.rs). On a Mac also macOS 14.5 or later and Xcode Command Line Tools, and on Windows the [Microsoft C++ Build Tools](https://v2.tauri.app/start/prerequisites/#windows).

```sh
npm install
npm run tauri dev
```

Development builds keep their own data and leave your Keychain or Credential Manager alone. Their key is a plain file next to the database, so use sample projects with them. To build the app itself:

```sh
npm run tauri build
```

Both commands also package the extension, because the app carries it along. Before running `cargo` directly in a fresh checkout, run `npm run extension` once.

## Work on it

| Command | What it does |
| --- | --- |
| `npm run dev` | The interface in a browser, with made-up projects |
| `npm run extension` | Packages the editor extension as `extension/env-manager.vsix` |
| `npm test` | Tests for the interface and the extension |
| `cargo test` in `src-tauri` | Tests for the parser, encryption, database, lock, export, import, folder watching, restore and editor permissions |
| `cargo test key_store -- --ignored` in `src-tauri` | Keychain or Credential Manager test. Adds a temporary item and removes it |
| `node scripts/check-windows.mjs app` | On Windows, after `npx tauri build --debug --no-bundle`: opens the real app and tries it with made-up projects |
| `npm run release -- --local` | Runs all tests and builds a `.dmg` for this Mac. [How to release](docs/RELEASE.md) (in Indonesian) |

GitHub Actions runs all of this on a Mac and on Windows for every push, and builds the Windows installer.

Development builds started with `ENV_MANAGER_TEST=1` skip Touch ID and Windows Hello, use a separate clipboard and only pretend to change the login item, for automated checks. `ENV_MANAGER_DATA_DIR` moves their data somewhere else. Release builds have neither switch. To point the extension at such a build, start the editor with the same `ENV_MANAGER_DATA_DIR` and `--extensionDevelopmentPath` set to `extension`.

macOS refuses notifications from apps in a temporary folder or without a signature, so run a bundled app from a normal place to see them.

## License

[PolyForm Noncommercial 1.0.0](LICENSE). You may use, change and share Environment Manager for any noncommercial purpose. Selling it, or using it commercially in another way, isn't allowed.
