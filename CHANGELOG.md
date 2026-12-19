# Changelog

## 1.4.1

### Fixed

- When Silo has no settings file yet and its first start is a clicked
  link, the picker takes clicks and keys, so the link can be opened.
  Keys went to the Settings window and the link could not be opened. On
  Xfwm4 and Openbox the keys still go to Settings until the picker is
  clicked.
- On GNOME and KDE with focus following the mouse, the picker stays open
  when the pointer moves onto another window, as on Hyprland and Sway. It
  closed there, and the link was lost. See #21.
- Where focus follows the mouse, the picker stays open as the pointer
  moves onto another window on labwc, COSMIC, Xfce, Cinnamon, MATE,
  Pantheon and sessions that run KWin without Plasma. It closed on
  losing focus, and the link was lost. Silo finds which program gives
  windows focus and reads that program's own setting.
- Opening Settings from the picker with its gear keeps the link: the
  picker stays open while a Silo Settings window is open, the Welcome
  window on a first run included, and comes forward when the last one
  closes. Where it closed on losing focus, Settings taking focus closed
  it and the link was lost.
- On Openbox, the window manager LXDE uses, a click in another window or
  Alt+Tab to one closes the picker where Openbox's settings say focus is
  given by a click. It stayed open there until Escape or a choice. It
  closes once another window has focus, so dragging it or holding
  Alt+Tab while choosing a window leaves it open. Where focus follows the
  mouse, or Silo can't read Openbox's settings, the picker waits.
- When a rule's browser or profile can't be found, the picker opens with
  a line saying which rule and which browser, and a button to that rule
  in Settings. "Always" on the browser you choose gives that rule that
  browser. The same goes for the browser for links that no rule matches,
  with a button to the Rules page, and "Always" makes a rule for the
  link. The picker waits while Settings is open, and when the missing
  browser has been put right there, the browser the link now goes to is
  highlighted. A link whose rule's browser was gone opened in the browser
  for links that no rule matches, or in the picker with no reason given.
  With one browser left it opened in that browser.
- When the settings file can't be read, a clicked link shows the picker
  with a message that none of your settings were used for it and a
  button to open Settings. When no browser is found, the message shows
  alone and says the link wasn't opened. Rules were not applied and
  nothing said so. With one browser the link opened at once, and with
  only browsers added by hand Silo said to install a browser.
- "Always" in the picker, while the settings file can't be read, says
  that the choice can't be saved and that the link opens in the browser
  you chose when the message is closed. With a mistake in the file it
  showed the message written for Settings, and with a file that can't be
  opened it said only that the change hadn't been saved.
- Settings says it can't read the settings file when the file can't be
  opened at all, as when its permissions have been removed. It said the
  file had a mistake in it. A change in Settings refused for that reason
  gets the same message, where it said only that the change hadn't been
  saved.
- A Google link that holds its destination after `url=` and nothing
  after `q=` opens that site, and rules apply to it. It was treated as a
  link to google.com.
- A Google or Outlook link that wraps anything other than a web address
  opens as it stands. A crafted one could hand the browser an address
  that was not a web address.
- Only google.com, google.cat and Google's country domains, such as
  google.de and google.co.uk, are treated as Google links. A site such as
  `google.example.net` opens as the link says. It was unwrapped as if it
  were Google's.
- A rule for a domain, path or extension with accented letters, or for a
  path with spaces, such as `münchen.de` or `example.org/my docs`,
  matches its links. It was saved and never matched. Such a rule, now
  matching, is used ahead of any rule below it that matches the same
  link.
- Beta, dev, canary, snapshot and nightly builds of Chrome, Brave,
  Vivaldi, Edge and Opera, where the browser has them, list their own
  profiles. Each listed the stable browser's profiles, if there were any,
  and choosing one could start it on a new, empty profile. A saved rule
  for a profile the beta does not have is shown as not found.
- The Edge Flatpak, Helium, Thorium, Yandex and other Chromium browsers
  whose profile folder is named after them list their profiles.
- A Chromium browser installed as a Snap, such as Brave, Vivaldi or Opera,
  lists the profiles inside the Snap. It listed those of the same browser
  installed the usual way, if there was one.
- A Floorp Snap lists the profiles inside the Snap. It listed those of
  Floorp installed the usual way, if there was one.
- A Chromium browser whose launcher gives it a profile folder of its own,
  as `--user-data-dir=/path`, lists the profiles in that folder. It
  listed those of the browser's usual folder.
- A rule, or the browser for links that no rule matches, set on a
  Chromium browser before it had any profiles, moves to the profile that
  browser opens on a plain start: the one its launcher names, or the one
  it last used. It moved to the profile whose folder is named Default,
  and with no such folder it was left pointing at no browser.
- Firefox and Chromium, when their launcher puts Snap's folder on its
  search path, are not taken for a Snap, and list their own profiles.
  They were taken for a Snap.
- Your own copy of a browser's launcher file in
  `~/.local/share/applications` takes the place of the system one, so the
  browser starts with the options you added to it. The system file was
  read in its place.
- With `XDG_DATA_DIRS` set but empty, the browsers installed from the
  system's packages are listed. None of them was.
- A file opened by its path, with a `#`, `?` or `%` in its name, opens
  that file. The browser was given an address that named another one.
- A path with `..` after a folder that is a link to another folder opens
  the file the system would open. It could open another.
- `silo report.html`, a file named from the folder you are in, opens that
  file. It opened Settings.
- The picker names a local file as it is on disk. A file called
  `My File.PDF` was shown as `my%20file.pdf`, and "Always" for an accented
  extension saved it encoded.
- The helper that lets the browser extension talk to Silo passes Silo
  nothing that starts with `-`. It passed on whatever it was sent, so
  Silo could be handed an option, such as `--settings`, in place of a
  link.
- When Silo is the default browser, uninstalling it checks that the
  browser it makes the default is still installed, chooses another if
  not and says which browser is now the default, or that it could not
  set one. When the only other
  browsers were added by hand in Silo, it says that it can't make one of
  them the default. It tried to set the default to a browser whose
  program had gone, and said it had restored it.
- Uninstalling Silo makes your earlier default browser the default again
  when the settings file has a mistake in it, if the file still names
  that browser. It made another browser the default.
- When uninstalling has to choose a browser to be the default, it takes
  the one you chose for links that no rule matches, then one you have not
  hidden in Silo, and a hidden one only when no other is left. With no
  earlier default recorded, it could choose a hidden one.
- Uninstalling from a terminal whose list of application folders leaves
  out those of Flatpak and Snap makes an earlier default that is a Snap
  or Flatpak browser the default again. `xdg-settings` could not find it
  there.
- When uninstalling can't set the earlier default browser back, it says
  so, and says when `xdg-settings` isn't installed.
  Settings said the earlier browser had been restored whether or not it
  had, and `uninstall.sh` said nothing of the failure.
- When uninstalling can't remove Silo's desktop file, icon, the browser
  extension's helper or its settings, Settings and `silo --uninstall` name
  each one and why. The Uninstall tab passed over the desktop file, the
  icon and the settings in silence, so a desktop file left behind kept
  Silo in the system's list of browsers after it said Silo had been
  uninstalled.
- When a `mimeapps.list` names Silo and can't be changed, uninstalling
  says which list it is and that it may still name Silo as the default
  browser, then finishes. Settings passed over it in silence.
- The Uninstall tab removes the browser extension's helper, and
  says when Silo's program could not be removed, and when a package
  manager installed it, which then has to remove it. The helper was left
  behind and a program that stayed was not mentioned.
- Where `~/.local/bin/silo` is a link to the program, uninstalling
  removes both. The Uninstall tab left the link, leading nowhere, and
  `uninstall.sh` left the program.
- `uninstall.sh` removes Silo's icon and its lines in `mimeapps.list`,
  which it left behind.
- `uninstall.sh` finishes when there is no terminal to answer its
  question about the settings (it keeps them), and when Silo is the
  default and its settings file records no earlier default browser. It
  stopped with an error in both cases.
- `uninstall.sh` goes on past a file it can't remove, and exits
  with an error. It stopped at the first one.
- Uninstalling leaves a `mimeapps.list` that is a link as a link, and
  does not rewrite one that does not name Silo.
- `install.sh` upgrades Silo while it is open, and says when it is still
  open, as its window has to be closed for the new version to take
  links. It stopped with "Text file busy" and left the old version in
  place.
- `install.sh` stops and says why when a folder is where Silo's program
  goes. It said Silo was installed, and links did not open in it.
- Silo can be made the default browser when its program is in a folder
  with a space in its name. The file that lets the system start Silo
  named only part of the path, and the default could not be set.

### Added

- `silo --uninstall`, which `uninstall.sh` runs when the installed program
  can, uninstalls Silo from the command line in the same way as the
  Uninstall tab. `--keep-config` keeps the settings and rules.

### Changed

- On desktops whose focus setting Silo doesn't read, such as Wayfire,
  niri, i3 and IceWM, a click on another window leaves the picker open
  until you choose a browser or press Escape.
- Pressing Enter in the Open tab's address field opens the link.
- The filter on the Rules page finds a rule by its pattern as you would
  read it: `münchen` finds a rule saved as `xn--mnchen-3ya.de`, and
  `my docs` finds one saved with `%20`.
- A saved browser that can't be found reads `Not found:` before the name
  it was saved under in the Edit rule dialog and under "When no rule
  matches", so the words stay in view where a long name is cut off.
- While the Uninstall tab works, it shows a spinner and "Uninstalling
  Silo…", and the window waits until the report is shown. Each program
  the Uninstall tab runs has a time limit.
- When another browser is the default, the Welcome page says that
  uninstalling Silo makes it the default again if Silo is still the
  default then and the browser is still installed.
- Dependencies: serde 1.0.230 and serde_json 1.0.157.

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
