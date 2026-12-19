[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE)

# Silo

A browser picker for Linux. You click a link in an email, a chat or a document, and Silo asks which browser, and
which profile of it, should open the link.

If you use more than one browser, or more than one profile, a link from another app opens in whichever one is the
default. Silo asks you instead, and stops asking once you've told it where a site belongs.

## What it does

The first time you open Silo, its Welcome page has a button that makes it your default browser. Once it is, web
links you click outside a browser come to it, and it does one of these:

- If one of your rules matches the link, it opens the link in that rule's browser without asking.
- If no rule matches, it shows the picker, or opens the link in the browser you chose under "When no rule matches"
  on the Rules tab of Settings.
- If the picker would have only one entry, it opens the link there.

If the browser a rule or that setting names has gone, Silo shows the picker and says so.

The picker lists each profile as its own entry, so "Vivaldi - Work" and "Vivaldi - Personal" sit side by side. Click
one, or press 1 to 9 or 0 for the first ten. Click "Always" beside a browser and links to that site go straight to it
from then on. Escape closes the picker without opening anything. When a link ends in a Word, Excel or PowerPoint
file, the picker says Document, Spreadsheet or Presentation under the link's domain.

Where Silo knows your desktop gives focus to a window when you click it, the picker also closes when you click or
switch to another window. Otherwise it stays until you choose a browser or press Escape. While a Silo Settings window
is open, it stays either way.

## Browsers and profiles

Silo finds the profiles of these browsers, including their beta, dev and nightly builds:

- Chrome, Edge, Brave, Vivaldi, Opera, Chromium, Helium, Thorium and Yandex
- Firefox, Zen, Floorp, LibreWolf, Waterfox and Mullvad Browser

Copies of them installed as a Flatpak or a Snap have their profiles found too. Another Chromium-based browser has its
profiles found if its profile folder is named after it. Any other browser shows as one entry, and you can add a
browser Silo hasn't found, with its own command line, on the Browsers tab of Settings.

On that tab you can also hide browsers and profiles you don't use and change the order they appear in. A hidden
browser still opens the links a rule sends to it.

## Rules

Make a rule with "Always" in the picker, or on the Rules tab of Settings.

- `github.com` matches github.com and www.github.com.
- `*.corp.com` matches every subdomain of corp.com, but not corp.com itself.
- `github.com/no-faff` matches that path and everything under it, so `github.com/no-faff/silo` but not
  `github.com/other`.
- `contains:corp` matches every link with "corp" in its domain or path, such as `corp.com`, `intranet.corp.net/wiki`
  and `github.com/corp-tools`. Capitals don't matter, and the part of a link after `?` is not searched. If you paste a
  whole address after `contains:`, Silo keeps only its domain and path.
- `ext:pdf` matches every link whose path ends in `.pdf`.

When more than one rule matches, the one nearest the top of the list wins. A new rule goes at the bottom, unless Silo
can tell that a rule above would take its links, in which case it goes just above that rule. The arrows on the Rules
tab move rules up and down.

A rule can also say "Always show picker" for a site, so that you choose each time even when a browser is set under
"When no rule matches". Suspending rules on the Rules tab shows the picker for every link, even when you chose a
browser under "When no rule matches", until you turn them back on. The same tab exports your rules and settings to a
file, and imports a file in place of them.

## Tracking links

Outlook's SafeLinks and Google wrap links in a redirect through their own servers, with the real address inside.
Silo takes the real address out, even from a redirect inside another, and uses it for your rules, the picker and the
browser it opens. The browser goes straight to the real address, not through the redirect.

## Installing

Silo needs GTK 4.12 or newer and libadwaita 1.5 or newer. Recent releases of Debian, Ubuntu, Fedora, Arch and openSUSE
have them. Ubuntu 22.04 and Debian 12 have versions of both that are too old for Silo, and openSUSE Leap 15.6 has a
libadwaita that is too old. So do Linux Mint 21, Pop!_OS 22.04 and elementary OS 7, which are built on Ubuntu 22.04.

```bash
sudo apt install libgtk-4-1 libadwaita-1-0       # Debian, Ubuntu and distros built on them
sudo dnf install gtk4 libadwaita                 # Fedora
sudo pacman -S gtk4 libadwaita                   # Arch
sudo zypper install libgtk-4-1 libadwaita-1-0    # openSUSE
```

Download the [latest release](../../releases/latest), then:

```bash
tar xzf silo-1.4.1-linux-x86_64.tar.gz
cd silo-1.4.1
./install.sh
```

This puts the `silo` program in `~/.local/bin`, adds Silo to your app menu and installs the helper the Firefox
extension uses. Open Silo from your app menu, or run `silo`, and its Welcome page has the button that makes it your
default browser. It sets the default with `xdg-settings`, from the xdg-utils package.

## Settings

Run `silo` with no link to open Settings. Besides the Browsers and Rules tabs above, it has an Open tab. Paste a
link there to see the real address inside a SafeLinks or Google link, and open it in the browser you choose. Its
"Check URL" button opens Google's Transparency Report on that link in your browser.

## Firefox extension

[Open with Silo](https://addons.mozilla.org/firefox/addon/open-with-silo/) adds "Open with Silo" to the menu you get
by right-clicking a link in Firefox, so links inside the browser can go through your rules and the picker too. It
talks to Silo through the helper `install.sh` installs, which needs Python 3. It can't reach the helper from a
browser installed as a Flatpak.

## Privacy

Silo has no analytics or telemetry and doesn't connect to anything itself. Your rules and settings are kept in
`~/.config/silo/config.json`, or in `silo/config.json` under `$XDG_CONFIG_HOME` if that is set to a full path. If you
click "Check URL" on the Open tab, Google sees that link, because the button opens Google's Transparency Report on it
in your browser.

## Uninstalling

Open Settings, go to the Uninstall tab and click Uninstall. This removes your rules and settings too. From a
terminal, `silo --uninstall` does the same, and `silo --uninstall --keep-config` keeps your rules and settings. The
`uninstall.sh` in the download also uninstalls Silo, and asks first whether to delete them.

If Silo is your default browser when you uninstall it, the browser you had before Silo becomes your default again,
as long as it is still installed. If it isn't, or Silo doesn't know which it was, Silo makes another browser your
default and tells you which. If there is no other browser it can use, it tells you so. When `uninstall.sh` removes an
older Silo, it does this itself: it brings back the browser you had before if it is still installed, and otherwise
tells you to choose one.

Silo removes the program, its app menu entry, its icon and the Firefox extension's helper. It takes the lines naming
Silo out of your `mimeapps.list`, and removes its settings unless you chose to keep them. Anything it can't change or
remove, it names.

If a package manager installed Silo, the Uninstall tab and `silo --uninstall` leave the program in place and tell you
to remove it with your package manager.

## Building from source

You need Rust 1.92 or newer and the GTK 4 and libadwaita development packages:

```bash
# Debian, Ubuntu and distros built on them
sudo apt install libgtk-4-dev libadwaita-1-dev libglib2.0-dev build-essential pkg-config

# Fedora
sudo dnf install gtk4-devel libadwaita-devel glib2-devel gcc pkgconf-pkg-config

# Arch
sudo pacman -S --needed base-devel gtk4 libadwaita

# openSUSE
sudo zypper install gtk4-devel libadwaita-devel glib2-devel gcc pkgconf-pkg-config
```

```bash
git clone https://github.com/no-faff/silo.git
cd silo
cargo build --release
```

The program is then at `target/release/silo`. Run the tests with `cargo test --workspace`.

## Licence

[MIT](LICENSE)
