<p align="center">
<a href="https://apps.microsoft.com/detail/9N35JP1XQHVS?referrer=appbadge&mode=direct"><img src="https://get.microsoft.com/images/en-us%20dark.svg" height="56" alt="Get it from Microsoft" /></a>
<br />
<a href="https://github.com/MerkDesigns/RankDB/releases/latest/download/RankDB_installer.exe"> <img src="https://img.shields.io/badge/Download-Windows%20Installer-2ea44f?style=for-the-badge&logo=windows" /></a>
</p>

# RankDB

RankDB is a simple desktop app for tracking multiple Overwatch accounts in one place.

It helps you keep ranks, notes, currencies, login details, and account status organized without needing a spreadsheet.

![RankDB preview](docs/media/preview.gif)

## Primary features

- **Account switching:** switch the Battle.net app to another account with one click. RankDB can even enter your saved password for you. (GitHub version only, needs Battle.net installed)
- **Rank tracking:** Tank, Damage, Support and 6v6 ranks for all your accounts in one list, including predicted ranks (P) and placement match progress
- **Credential manager:** copy your email and password with one click. They stay out of the clipboard history, get cleared from the clipboard automatically, and can be protected with a master password
- **Account groups:** expandable and collapsible groups with drag and drop (for the actual degenerates with 1 million accounts)
- **Sorting:** sort all accounts by rank or currency, regardless of groups (click on the role or currency icons)
- **Rank reset:** reset all ranks at once when Overwatch does a full rank reset. Your past ranks are kept, and the latest reset can be undone
- **Encrypted backups:** export and import all your data in one password-protected file

## Secondary features

- Copy a BattleTag with the button next to the account name
- Share an account: copies its BattleTag, email and password together
- Track Mythic Prisms, Overwatch Coins, Overwatch Credits, Competitive Points and Legacy Points
- Notes and a country for each account
- Separate sections for banned accounts and accounts that need SMS verification
- Game dodge counter: log your dodged games to see how long the next comp ban will be
- Privacy mode, in case you stream and don't want everyone to see your account names
- Profile pictures and banners from your Overwatch profile (experimental)
- Animated background designs, accent colour, UI scale and column toggles
- Discord Rich Presence: shows that you're using RankDB while it's open
- Update check on start; you choose when to install

## Windows Warning

RankDB is not code-signed right now.

Because of that, Windows may show a warning like `Unknown Publisher` or `Windows protected your PC` when opening the installer.

This is expected for now. A code-signing certificate costs money, and the project does not currently have one.

## Privacy

RankDB is built to keep your data local.

- Your account data stays on your own machine
- Backup exports are password-protected
- E-Mails and passwords can be encrypted with a master password (Settings → Data)

As always, keep your PC secure and use a strong device password if you store account details locally.

## Install

Get RankDB from the [Microsoft Store](https://apps.microsoft.com/detail/9N35JP1XQHVS): the Store installs and updates it for you.

Or click the download button above, or go to the repository `Releases` section and download `RankDB_installer.exe`.
After the first install, future updates can be checked from inside RankDB. Updating from RankDB 0.3 keeps your accounts: they are moved over on the first start.

## Building from source

Requires [Node.js](https://nodejs.org/) 24, [Rust](https://rustup.rs/) and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for Windows.

```bash
npm install
```

```bash
npm run app:dev
```

`npm run check` typechecks, builds and runs `cargo check`. Interface text lives in
[`src/text/strings.json`](src/text/strings.json) ([editing guide](docs/EDITING-TEXT.md)).

Built with Tauri 2, React 19, TypeScript and SQLite.

## License

This project is licensed under the GNU General Public License v3.0.

See `LICENSE` for details.
