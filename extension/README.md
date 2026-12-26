# Environment Manager Desktop

Connects your editor to [Environment Manager](https://github.com/bhagaskuro/environment-manager), a free Mac app that keeps the `.env` files of all your projects in one encrypted place. No cloud, no account.

**You need the app.** [Download it from GitHub](https://github.com/bhagaskuro/environment-manager/releases), open it, then allow this editor when it asks. The extension does nothing without the app. For now both work on a Mac only. Windows and Linux are planned. It works in VS Code, Cursor, Antigravity IDE and other editors built on VS Code.

## What it adds

- Projects you open are saved in the app, also when they are outside your code folder.
- When you open a fresh clone whose `.env` was saved before, it offers to put the file back. Files that are already there are never replaced.

## What it sees

The extension only tells the app which folders are open. It never reads your env files or sees their values, and it makes no network connections: everything goes through a socket on your Mac that only you can open.

## License

[PolyForm Noncommercial 1.0.0](https://github.com/bhagaskuro/environment-manager/blob/main/LICENSE): free for noncommercial use.
