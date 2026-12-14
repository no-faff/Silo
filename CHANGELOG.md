# Changelog

## 1.4.0

### Added

- Rules can look for a word anywhere in a link's domain or path. A rule
  written `contains:foo` opens every link with foo in its domain or path
  in the browser you choose, so `contains:corp` catches `corp.com`,
  `intranet.corp.net/wiki` and `github.com/corp-tools`. It ignores
  capitals, does not look at what follows a `?` or `#`, and for a link
  wrapped by Outlook SafeLinks or Google it looks at the real
  destination. It finds a word in a domain written in its own letters,
  so `contains:münchen` matches `münchen.example`. An address pasted
  after `contains:` is saved as the part the rule looks at:
  `contains:https://foo.com:8080/x?q=1` is saved as
  `contains:foo.com/x`. Thanks to @kazukiii for suggesting it. See #20.
- The Add and Edit rule dialogs say so when a pattern cannot match any
  link, and do not save it until it is fixed: a `*` anywhere but a
  leading `*.` or a closing `/*` (such as `*foo*`, which never matched
  anything), a `*` or a leading dot after `ext:`, `ext:` with no
  extension, and `contains:` with no text. For `*foo*` the dialog
  suggests `contains:foo`. A rule already saved in one of these forms is
  listed as before and shows the same line when it is edited. The hint
  under the pattern names `contains:foo`.

### Changed

- The group on the Rules page is called "Link rules", not "Domain
  rules", and says that the rule nearest the top is used when several
  match. The Welcome page says rules can be words in a link.
- A rule you add goes ahead of an earlier rule that would catch its
  links, and that includes `contains:` rules: `contains:github.com/gist`
  goes ahead of `github.com`, and a domain rule made with the picker's
  Always button goes ahead of a `contains:` rule that matches the same
  link.
- Two rules whose patterns differ only in capitals are one rule: adding
  `GitHub.com` when `github.com` has a rule replaces that rule instead
  of listing a second. A `HTTPS://` in capitals at the start of a
  pattern comes off like a lower-case one.

### Fixed

- Pressing Escape in the Add or Edit rule dialog, or in the Add or Edit
  custom browser dialog, closes it without saving. Escape had saved
  whatever was typed.

## 1.3.1

### Added

- Mullvad Browser's profiles are listed, from where Mullvad Browser
  keeps them, and its Flatpak is recognised.
- The Rules page has a filter box under "Domain rules". It lists only
  the rules whose domain or browser holds the text, whatever the case.
  The cursor is in it when the page opens, Esc empties it and Esc in
  the empty box closes Settings. The move arrows are hidden while it
  holds text. Deleting, moving, adding or editing a rule keeps the
  filter, and a rule saved while the filter would hide it clears the
  filter.
- Silo says when it cannot read or save its settings file. Settings
  opens with a message giving the file's path and the line and column
  of the mistake, and the same message comes up when a change is
  refused. A change that cannot be saved for any other reason (a
  read-only folder, a full disk, no permission) shows "Silo couldn't
  save your settings" with the file's path and the error. In the
  picker, "Always" shows the message and then opens the link. A switch
  or choice whose change was not saved goes back to the saved setting,
  and a custom browser whose deletion was not saved stays in the list.
  Importing a settings file replaces one that cannot be read, and an
  import that cannot be saved says so.
- Custom browsers are in the same list as the browsers Silo finds. The
  Browsers page in Settings has one list, titled "Browsers", and a
  custom browser's row has edit and delete buttons, then the same
  switch and arrows as the others. A custom browser can be hidden from
  the picker and moved up and down it, and the picker shows the same
  order as Settings. One with no saved place comes after the found
  browsers, in the order it was added. The "Custom browsers" group
  below the list holds one row, "Add custom browser".
- Each custom browser can be edited. The edit button opens the Add
  custom browser dialog filled in, headed "Edit custom browser", with a
  Save button. Saving changes the browser where it stands in the list,
  and the rules, the fallback, the place in the picker order and the
  hidden setting that named it follow the change.
- The Add and Edit custom browser dialogs show one line under the hint
  when something needs attention. Add or Save stays greyed out while
  the line is one of these: "You already have a custom browser called
  ...", "The command has a quote that isn't closed.", "The arguments
  have a quote that isn't closed." or `Silo already lists this browser
  as "..."`. "Silo can't find this program." shows in the warning
  colour and still allows saving. A command that is an existing file is
  never taken as having a quote that isn't closed, so a file chosen
  with Browse whose name holds an apostrophe is accepted.
- A custom browser that cannot start shows a message that says why: its
  program cannot be found, is a folder, is a file with no permission to
  run or is not a program this computer can run, or a quote in its
  command or arguments is never closed. Any other failure shows the
  system's own error text. The message has an "Open Settings" button
  that opens that browser's edit dialog. It shows over the picker and
  over Settings. For a link that a rule, the browser for links no rule
  matches or the only browser opens, it appears in a window of its own,
  and Silo stays open until it is answered. The
  messages for a malformed link and for no browsers found appear the
  same way.
- Deleting a custom browser that rules or the browser for links no rule
  matches open asks where those links open instead. The dialog says how
  many rules use it and whether it opens links no rule matches, and
  offers "Open them in" with "Show the picker" chosen and the browsers
  the picker shows after it. Cancel changes nothing. Delete points those
  rules and the fallback at the chosen browser, or with the picker
  chosen makes the rules "Always show picker" rules, with their
  patterns kept, and sets the fallback to "Show the picker". A custom
  browser that nothing uses is deleted at once.
- Silo replaces a custom browser, such as one made to reach a Firefox
  profile Silo could not list, with the listed browser that runs the
  same thing. When Silo loads its settings, a custom browser that
  starts the same program with the same arguments as exactly one listed
  browser is replaced by it. The rules and the fallback that opened the
  custom browser open the listed browser, in the same place. The listed
  browser takes the custom browser's name unless it has a name chosen
  in Settings or another browser shows that name. It takes the earlier
  place in the picker order of the two that were shown, and is hidden
  only if both were hidden. A profile folder that has moved, such as
  from `~/.mozilla/firefox` to `~/.config/mozilla/firefox`, is followed
  once the old folder is gone. A custom browser that differs in any way
  stays as it is, and the Add custom browser dialog does not add one
  that would be replaced. Thanks to @flurdy for reporting it. See #18.
- A custom browser shows the icon of the browser it runs, in the picker
  and in Settings. One whose command starts with the program and fixed
  arguments of a browser Silo has found takes that browser's icon:
  `firefox --new-window` takes Firefox's, and so does a path to the
  same program through a symbolic link. When several found browsers
  match, the one whose command is longest wins, and the first found on
  a tie. A `flatpak run` command takes the icon of the found browser
  that runs the same Flatpak app. A command that matches no found
  browser has the generic icon. Thanks to @flurdy for reporting it. See
  #18.

### Fixed

- Firefox profiles made in Firefox's profile manager are listed in the
  picker under their own names, and each opens in its own profile, also
  while Firefox is already running in another. Firefox is found in
  `~/.config/mozilla/firefox` as well as `~/.mozilla/firefox`, and a
  Flatpak browser is given the profile's folder as it sees it. On newer
  setups Firefox had shown as a single entry without its profiles.
  Thanks to @flurdy for reporting it. See #18.
- LibreWolf, Floorp and Zen are found in their newer folders under
  `~/.config`, and Zen's Flatpak is recognised. A LibreWolf Flatpak
  installed new keeps its profiles in `config/librewolf/librewolf`.
- Snap versions of Firefox and Chromium are found where the snaps keep
  their files.
- Profiles are listed in the same order every time. The order had
  varied from one run to the next.
- A `#` or `;` in a profile's name or folder is kept. It had cut the
  name short.
- A rule on a hidden browser or on a browser added by hand shows that
  browser's name in Settings. It had shown "(not found)" or a file
  name. Editing such a rule keeps its browser, where saving had turned
  it into "Always show picker". Thanks to @flurdy for reporting it.
  See #18.
- A rule or the fallback that points at a hidden browser opens it.
  Hiding a browser takes it out of the picker only; the picker had been
  shown instead. The "When no rule matches" row names a hidden
  fallback.
- A link matching an "Always show picker" rule shows the picker also
  when a fallback browser is set, and with rules suspended every link
  shows the picker. Both had opened the link in the fallback browser.
- Editing a rule keeps its place in the list. It had moved to the
  bottom, which changed which rule matched first.
- The Browsers page shows a renamed browser or profile under its new
  name, as the picker and the rules list do.
- Settings opens as one window. Running Silo again, clicking the
  Settings button in the picker, saving a rule, adding a browser,
  importing, the move arrows, the refresh button and "Set as default
  browser" had each been able to leave a second Settings window open.
- The move arrows, delete and edit on the Rules page act on the rule
  clicked, also when two rules share a pattern. After a rule had been
  deleted, the arrows could move a different one or make Silo quit.
- The picker stays open on Hyprland and Sway until a browser is chosen
  or it is closed with Esc or the close button. By default both give
  focus to the window under the mouse, and the picker had closed as
  soon as the pointer left it. Elsewhere, switching to another window
  still closes it. Thanks to @ab1nn for reporting it. See #21.
- Clicking the gear in the picker, or Open Settings in a message over
  it, opens Settings on GNOME and KDE. Silo had often crashed, because
  the picker was closed while GTK was still handling the change of focus
  to the Settings window.
- A picker that stays open while Settings is open, on Hyprland, Sway
  and X11 desktops, shows the browsers as Settings has them. A
  browser corrected, renamed, hidden, moved, added or deleted in
  Settings changes in the picker, the highlighted row stays on its
  browser, and a corrected command is the one that opens the link. If
  every browser is hidden or deleted the picker closes and Silo says
  that no browsers were found. The picker had opened a browser with
  the command it had when it was built.
- Names and addresses holding an `&` are shown as written: a custom
  browser named "Tom & Jerry", a browser or file name with an `&`, a
  rule's pattern and the real destination of a wrapped link on the Open
  page. They had shown blank or kept the previous text.
- A rule made with "Always" in the picker, or with Add rule in
  Settings, goes ahead of the first earlier rule that matches the same
  links, and stays behind an earlier rule that is more specific. It had
  been added at the end, so an earlier rule such as "*.example.com" set
  to show the picker was found first and the new rule never applied.
  Clicking "Always" again for a site that already has such a rule moves
  the rule ahead in the same way.
- Settings saved for a Firefox profile follow it when its folder moves,
  for example from `~/.mozilla/firefox` to `~/.config/mozilla/firefox`,
  to the one profile of that browser with the same folder name. They
  had stopped matching.
- A rule or the fallback on a profile from Firefox's profile manager
  opens it while its folder is there, also when Firefox's list of
  profile groups cannot be read in full, and Settings does not list the
  rule as stale. It had opened the fallback browser or shown the
  picker.
- A Flatpak or Snap copy of Chromium, Chrome, Brave or another
  Chromium-based browser lists the profiles in its own folder. It had
  listed the profiles of the copy installed the usual way. A Flatpak
  command that names the program as a separate word, such as
  `--command chromium`, finds its app.
- Setting Silo as the default browser records the browser it replaces
  first, and changes the default only once that record is saved. If it
  cannot be saved, Silo says so and the default stays as it was. The
  default had changed first, so a record that could not be saved was
  lost and uninstalling Silo could not put the old browser back.
- While Silo was being set as the default browser, Settings kept a
  processor core busy until it had finished. It checks every 50
  milliseconds.
- A settings file with a mistake in it is left as it is. Silo had read
  it as the default settings, and the next change, in Settings or by
  choosing a browser in the picker, saved the defaults over it and lost
  every rule. An empty settings file is written over like a missing one.
- A browser that cannot start shows "Failed to open browser" with the
  error when a rule, the browser for links no rule matches or the only
  browser opens it, and when the Open button or the Check URL row on
  the Open page of Settings sends a link to it. Silo had written the
  error to the terminal and shown nothing.
- A `~` at the start of a word in a browser's command or arguments is
  the home folder, as in a shell, so a custom browser typed as
  `~/Apps/browser.AppImage`, or with `--profile ~/folder`, starts.
  Arguments with a quote that is never closed show "Failed to open
  browser" and the link is not opened without them. Silo had passed the
  `~` on as written, and had opened the link without arguments it could
  not read.
- A custom browser whose program is in a folder with a space in its
  name starts, such as a program chosen with the Browse button from
  "My Apps". When the whole command is one existing file, Silo runs
  that file as it stands. The command had been split at the space, so
  the program never started.
- A custom browser whose command has the link inside an argument, such
  as `chromium --app=%u`, is started with the link in that argument.
  Only an argument that starts with `-` and holds no space, quote or
  character a shell reads is filled in, so a link is not put into text
  that a program such as `sh -c` runs. A `%u` that cannot be filled in,
  as in `sh -c "browser %u"` or `chromium app=%u`, is left as written
  and the link goes last in the command, as it does for a program whose
  path holds `%u`. The browser had been passed the text `--app=%u` and
  no link, and a `%u` anywhere in the command had stopped the link
  being added.
- A browser whose desktop entry gives its icon as the path of an image
  file shows that image in the picker and in Settings, for found and
  custom browsers alike. It had shown a placeholder icon.
- Deleting a custom browser deletes only the one saved with that name,
  command and arguments, and removes its place in the picker order and
  its hidden setting, so a browser added later under the same name
  starts shown and last. Deleting had removed every custom browser with
  that name and command, and had left its place and hidden setting
  behind.

### Changed

- Enter in any field of the Add rule and Add custom browser dialogs
  presses Add, and the Add button is greyed out until the pattern, or
  the name and the command, have text.
- The cursor is in the Pattern field when the Add rule dialog opens.
- On the first run, rules, the fallback, the browser order and hidden
  or renamed browsers saved by an earlier version move to the new
  profile entries. A rule on the single Firefox entry goes to the
  install's default profile, and in a profile group to the group's
  original profile. If the list of profiles cannot be read, the
  settings stay as they are and keep working.
- Settings saved for a Chromium browser while it was listed once,
  without profiles, apply to its Default profile once its profiles are
  found.
- Building Silo needs Rust 1.92, and Silo includes the SQLite library
  to read Firefox's profile groups.
- Dependencies: serde_json 1.0.154 and url 2.5.9.
- Code tidied to Rust's clippy lints: the picker takes its link,
  heading, hint, redirect note, document type and rule pattern as one
  `Link`, and two tests no longer borrow what is already a reference or
  spell out a long tuple type.
- A GitHub Actions workflow builds Silo, runs `cargo test --workspace`
  and runs `cargo clippy` with warnings as errors on every push and
  pull request.
- The launcher's tests that start programs run one at a time. Tests
  cover the text of each launch failure, the Add dialog's check for a
  missing program, and the place and icon a listed browser has after it
  replaces a custom one.

## 1.2.2

### Fixed

- The picker stays open while its edge is dragged to resize it, and
  closes when another window takes focus. Grabbing the edge closed the
  picker before it could resize, so a picker that had become too wide
  could not be made narrower.

### Changed

- The picker opens 600 pixels wide until it has been resized.

## 1.2.1

### Fixed

- The release download contains the built `silo` program and its
  install script. The 1.2.0 download had only GitHub's source code
  archives, so installing it meant building Silo first.
- The About page shows the release's own version number. The 1.2.0
  build showed 1.1.0.

### Changed

- The add custom browser dialog has a button to choose the program
  file, fills in the name from the file name and says when a custom
  browser is needed. Its hint mentions AppImages.
- Silo builds against one copy of the GLib library, the one GTK uses.
- Dependencies: serde 1.0.229, serde_json 1.0.151, configparser 3.3.0
  and dirs 7.0.0.
- Code tidied to Rust's clippy lints: `Config` derives its defaults,
  and nested `if` blocks in the browser name cleaner, picker and
  settings are collapsed.
- The repository runs GitHub's CodeQL code scanning and Dependabot
  dependency checks.

## 1.2.0

**Local files**
- Silo handles local file paths and `file://` links, for example from
  VS Code's "Open in External App". A file path opens the picker
  rather than the settings window, the picker shows the file type,
  and an `ext:` rule pattern picks a browser per file type

**Picker**
- Once and Always buttons on every row: open a link just this once,
  or save a rule for that site. Clicking the row itself opens it once
- The picker does not list Silo itself
- The picker opens tall enough for nine browsers

**Settings**
- Arrow buttons on the Browsers tab set the order of the picker list
- Arrow buttons on the Rules tab set rule priority, and the first
  match wins
- Browser names drop a trailing "Web Browser" or "Browser", so "Brave
  Browser" shows as "Brave"

**Browser extension**
- The install script sets up a helper that lets the Silo Firefox
  extension hand links straight to Silo, and the uninstall script
  removes it

## 1.1.0

A large release that brings Silo to feature parity with BrowserPicker
on Windows and beyond what any other Linux browser picker offers.

### New features

**Flatpak and Snap support**
- Profile detection now checks Flatpak paths (`~/.var/app/`) and Snap
  paths (`~/snap/`) alongside standard locations
- Browsers installed via Flatpak or Snap are detected and their
  profiles expanded correctly

**Redirect unwrapping**
- Outlook SafeLinks URLs are unwrapped to show the real destination
- Google redirect URLs (`google.com/url?q=...`) are unwrapped
- Nested redirects are handled (SafeLinks wrapping a Google redirect
  wrapping the real URL), up to 10 levels deep
- The picker shows the real domain and a "Unwrapped from a redirect"
  indicator
- Rules match against the unwrapped URL, not the wrapper
- Tracking redirects are bypassed entirely: the tracking service never
  receives the click

**Path-based rules**
- Rules can now include a path: `github.com/no-faff` matches
  `github.com/no-faff/silo` but not `github.com/other`
- Wildcards supported: `*.corp.com`

**Exception rules**
- A rule with "Always show picker" forces the picker for that domain,
  even if a fallback browser is set

**Stale rule detection**
- Rules pointing at a browser that's been hidden or uninstalled show a
  warning icon and "(not found)"

**Suspend rules**
- Toggle to temporarily bypass all rules and show the picker for every
  link

**Office document detection**
- URLs ending in .xlsx, .docx, .pptx (and legacy formats) are labelled
  in the picker as Spreadsheet, Document or Presentation

**Settings redesign**
- Six tabs: Welcome, Browsers, Rules, Open, About, Uninstall
- Welcome tab with guided introduction covering all features
- Browsers tab: hide/show browsers and profiles, add custom browsers,
  re-detect button
- Rules tab: add/edit/delete domain rules, "When no rule matches"
  fallback setting (replaces the old "Always ask" toggle and separate
  fallback browser), suspend toggle, config export/import
- Open tab: paste a URL and open it in any browser, real-time redirect
  unwrapping display, safety check via Google's Transparency Report
- About tab: version (from Cargo.toml), GitHub, report issue, donate
- Uninstall tab: standalone, shows previous default browser name

**Config export/import**
- Export your settings and rules to a JSON file
- Import from a file, with validation (invalid files are rejected, not
  silently applied) and confirmation dialog before overwriting
- Toast notification on successful export

**Safety check**
- Check any URL against Google's Transparency Report for known threats
- Opens in whichever browser you've selected on the Open tab

**Custom browsers**
- Add browsers that weren't auto-detected (AppImages, manual installs,
  command-line tools)
- Name, command and optional arguments

**First-run flow**
- Welcome page explains what Silo does and what each tab is for
- Shows which browser is currently the default and confirms it will be
  restored on uninstall
- "Set as default browser" runs in a background thread with progress
  feedback, doesn't freeze the UI
- Close guard warns if you haven't set Silo as default
- Previous default browser is recorded immediately, not just when the
  button is clicked

**Picker improvements**
- Domain displayed prominently at the top
- Redirect indicator shown below domain
- Office document type shown below domain
- Settings gear button in the header bar
- "Always use for..." toggle now has a subtitle explaining it creates
  a rule
- Toggle hidden when there's no domain
- Auto-closes when you click away from it
- Number keys 1-9 and 0 for quick selection

**App icon**
- Silo icon embedded in the binary and auto-installed to the icon theme
- Launcher .desktop file (without browser registration) installed on
  startup so Silo appears in the app launcher before being set as
  default

### Bug fixes

- Uninstall now cleans mimeapps.list to prevent Silo re-registering as
  default when the .desktop file is recreated
- Uninstall falls back to any installed browser if the previous default
  wasn't recorded
- Silo no longer records itself as its own previous default browser
- Settings window no longer closes when deleting a rule or custom
  browser
- Registration failure re-enables the button and shows the error
- Registration times out after 30 seconds instead of hanging forever
- Import validates JSON before saving (invalid files show an error
  dialog instead of silently wiping config)
- About tab links use GTK UriLauncher instead of raw xdg-open
- Display::default() guarded against missing display
- install.sh works in both repo and release tarball layouts
- Rules list refreshes when settings window regains focus
- Config not recreated after uninstall

### Other changes

- Version number in About tab read from Cargo.toml
- URL processing debounced on the Open tab (300ms)
- README rewritten with comparison table against Junction,
  Linkquisition, Linklever and BrowserPicker
- desktop_file::find_by_id() for looking up browser names from .desktop
  files without profile suffixes
- config::try_load_from() for validated config loading

## 1.0.0

Initial release.

- Browser picker popup with keyboard shortcuts
- Automatic profile detection for Chromium and Firefox families
- Domain-based rules with "Always use for..." toggle
- Fallback browser setting
- Settings window with rules management
- Register as default browser
- Uninstall with previous browser restore
- Single-instance via D-Bus activation
- App icon
