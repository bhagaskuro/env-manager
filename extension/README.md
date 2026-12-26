# Environment Manager Desktop

Connects your editor to [Environment Manager](https://github.com/bhagaskuro/environment-manager), a free app for Mac and Windows that keeps the `.env` files of all your projects in one encrypted place. No cloud, no account.

**You need the app.** [Download it from GitHub](https://github.com/bhagaskuro/environment-manager/releases), open it, then allow this editor when it asks. The extension does nothing without the app. It is out for Mac. The Windows version is being tested, and Linux is planned. It works in VS Code, Cursor, Antigravity IDE and other editors built on VS Code.

## What it adds

- Projects you open are saved in the app, also when they are outside your code folder.
- When you open a fresh clone whose `.env` was saved before, it offers to put the file back. Files that are already there are never replaced.

## What it sees

The extension only tells the app which folders are open. It never reads your env files or sees their values, and it makes no network connections: everything stays on your computer, in a connection that other users can’t open.

## License

[PolyForm Noncommercial 1.0.0](https://github.com/bhagaskuro/environment-manager/blob/main/LICENSE): free for noncommercial use.
