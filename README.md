<p align="center">
  <img src="assets/logo.svg" width="96" alt="zx logo">
</p>

<h1 align="center">zx</h1>

<p align="center">
  <strong>A rofi-style app launcher for Windows, written in Rust.</strong><br>
  Instant apps, fuzzy file search, math and web from one bar.<br>
  Styled with <a href="https://github.com/zelkru/ash">Ash</a>.
</p>

<p align="center">
  <a href="https://zx.euxora.net">Website</a> ·
  <a href="https://github.com/zelkru/zx/releases/latest/download/zx-setup.exe">Installer</a> ·
  <a href="https://github.com/zelkru/zx/releases/latest/download/zx.exe">Portable</a> ·
  <a href="https://github.com/zelkru/zx/releases">All releases</a>
</p>

<p align="center">
  <img src="docs/apps.webp" width="640" alt="zx listing the apps that match a few letters">
</p>

Press `Win+S` and type.

| Type | Get |
| --- | --- |
| `steam` | Apps, with the ones you use most on top |
| `12*(3+4)` | The answer. `Enter` copies it |
| `! report` | Files and folders on every drive |
| `. weather` | A web search, or the page if it is an address |
| `?` | Every shortcut, inside zx |

- **Finds everything.** Every file on your fixed drives, with fuzzy matching in the style of fzf.
- **Stays current.** New, moved and deleted files show up the next time you open it.
- **Light.** Drawn on the CPU, with no GPU, web view or runtime. It sleeps until you call it.
- **Yours.** Change the hotkey, prefixes, search engine, font, size and colors.
- **Private.** No account, no telemetry and no network access. Searches open in your browser.

<p align="center">
  <img src="docs/files.webp" width="49%" alt="A fuzzy file search that matches a folder and a file name">
  <img src="docs/math.webp" width="49%" alt="A calculation with its result">
</p>

## Get it

- **Installer:** [zx-setup.exe](https://github.com/zelkru/zx/releases/latest/download/zx-setup.exe) adds zx to the Start menu and can start it with Windows. It needs no administrator rights. Run a newer one to update.
- **Portable:** [zx.exe](https://github.com/zelkru/zx/releases/latest/download/zx.exe) is the whole app. Put it anywhere and run it.

Neither is signed, so if SmartScreen warns you, choose **More info**, then **Run anyway**.

It lives in the tray. Right-click the icon to see your version, change the hotkey, start it with Windows, edit the config, rebuild the index, check for updates or quit.

## Keys

Type `?` in zx to see all of this. `Enter` on a line tries it.

<p align="center">
  <img src="docs/help.webp" width="640" alt="The help, listing what to type and which keys to press">
</p>

| Key | Action |
| --- | --- |
| `Enter` | Open |
| `Ctrl+Enter` | Show in its folder |
| `Ctrl+Shift+Enter` | Run as administrator |
| `Up`, `Down`, `Tab` | Move through the results |
| `F1` | Show the help |
| `Esc`, `Win+S` | Close |

To use another key instead of `Win+S`, choose **change hotkey** in the tray and press it.

## Searching files

Words match in any order, in the name or the folders above it. `rdme jot` finds `jot\README.md`.
Among the results, files you opened from zx before come first.

| Type | Match |
| --- | --- |
| `src/main` | Part of a path |
| `'word` | Exactly this, no fuzzy matching |
| `^word` | Names that start with it |
| `*.pdf`, `.pdf$` | Names that end with it |
| `!word` | Leave these out |

## Config

`%USERPROFILE%\.config\zx\config.toml` is created when you choose **edit config** in the tray, and read again every time zx opens.
Set `ZX_CONFIG` to use another file.

```toml
hotkey = "win+s"
files_prefix = "!"
web_prefix = "."
search_url = "https://www.google.com/search?q={}"

font = "IosevkaTerm Nerd Font Mono"   # falls back to Cascadia Mono
font_size = 18.0
width = 640.0
rows = 8
exclude = ['$Recycle.Bin', 'System Volume Information']

[colors]
background = "#000000"
accent = "#6a9fb5"
```

[assets/config.toml](assets/config.toml) lists every option.

## Build

Needs Docker and [mise](https://mise.jdx.dev). Rust, MinGW and NSIS stay in the container.

```sh
mise run build     # writes dist/zx.exe
mise run package   # writes dist/zx-setup.exe too
mise run test
mise run lint
```

`python scripts/make-icon.py` regenerates the logo and icon in `assets/`.

Want to help? Read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Good to know

- zx runs without administrator rights, so folders your user cannot open are not indexed.
- While a window running as administrator has the focus, Windows hides the keyboard from zx and `Win+S` opens Windows Search.
- Memory grows with the number of files. With 566,000 of them, zx used about 40 MB after starting and 50 to 60 MB after some searches.
- With 634,000 files, on a 12-thread CPU, file searches showed their first results in 4 to 90 ms and all of them in 4 to 140 ms.

Built with Rust, Win32 and Direct2D. [MIT](LICENSE) licensed.
