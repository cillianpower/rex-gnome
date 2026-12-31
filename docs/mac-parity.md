# How rex-gnome compares with Rex for Mac

rex-gnome aims to feel familiar to Rex for Mac users, with GNOME parts. This page compares the two apps. The Mac measurements come from Rex 1.0.0 (build 2275). The links, the actions, and the clicks on tabs come from Rex 1.0.2 (build 2522).

Sizes are in points, from the accessibility tree and screenshots of the Mac app. Colors are from the opaque "Classic" interface style, which suits GTK better than the glass styles.

## Layout

| Part | Rex for Mac | rex-gnome |
| --- | --- | --- |
| Toolbar | 46 high. Window controls, session button, tab tray, then Activity, Command Palette, New Tab. | An `AdwHeaderBar`, 46 high. Sidebar toggle, session button with the host beside the session's name, tab tray, then Activity, Command Palette, New Tab, window controls. |
| Toolbar place | Above or below the panes, or a sidebar on the left or right. It can show on hover, or stay hidden until Reveal Toolbar. | Same. |
| Tab tray | 34 high, fully rounded. Pills 30 high, 66 to 242 wide, no gap. Scrolls when full. | Same shape. Pills size to their title, up to 26 characters. Scrolls when full, and a title of up to 12 characters stays whole. The active tab scrolls into view, and stays there when titles change. Tabs can fill the toolbar. A tab has a close button on hover, and a middle click closes it. |
| Tab icons | A tile for each pane, up to 5, with the focused pane's in front. About 180 program glyphs, in color. | An icon for each pane, up to 5. 17 symbolic icons for kinds of program, in color. |
| Selected tab | Raised pill with a hairline outline and a soft shadow. | Same. |
| Panes | Cards with a 10 radius, 8 apart, 8 from the window's edge. Compact panes have lines between them. | Same. |
| Pane header | 36 high. Icon, program name, then the directory, dimmed. Buttons on the focused pane only: split right, split down, float, zoom, close. Always shown, shown on hover, or hidden. | Same. The icon follows the program, and a floating pane also has a minimize button. A header that shows on hover lies over the terminal. |
| Focus | The focused pane has full-strength text and a brighter border. Others drop to 70% opacity. A setting adds a colored highlight. | Same. |
| Exited program | An "Exited" pill at the top right of a pane that stays open. | Same, with the exit code when it is not zero. |
| Terminal inset | 10 left, 2 below the header. Padding X and Padding Y change it. | 10 left and right, 6 above and below. The same two settings change it. |
| Sidebar | 240 wide, and its edge drags. The app keeps the width. Host, then sessions as small headings, then tabs as rows 30 high. No indentation. Buttons on hover: New Session and Collapse Host on a host, New Tab and Collapse Session on a session, and a close button on a tab. A middle click closes a tab. A bar below with Filter Hosts, New Session, and Add Remote Host. | Same structure and the same buttons, in an `AdwOverlaySplitView`. The edge drags from 160 to 480 wide, and to half of the window at most. The filter is in the top bar. A plus button beside it opens a menu with New Session and Add Remote Host…, so the bar below has only Filter Hosts. A middle click closes a tab. Tab rows drag to a new place, or onto another session. Session headings drag to a new place. |
| Palette | 330 wide, rows 28 high, 16 radius, a footer with key hints. | A menu of a `GtkMenuButton` in the toolbar, 420 wide, to fit longer key names. It hangs from the search button, the session button, or the Activity button. Rows 28 high. The footer offers Ctrl+Return to change a command's shortcut. |
| Session picker | A small menu under the session button. | The palette, with sessions grouped by host and a row that creates one. |
| Settings | A window with a list of sections, a search field, and a Developer section. | A dialog with the same nine sections and a search field. It has no Developer section. |
| Menus | A menu bar, and menus on a right click. | Menus on a right click: on a tab, a pane header, a terminal, the rows of the sidebar, and the empty part of the toolbar and the sidebar. The menu of a session has the rows of the Mac app, and rows that collapse sessions. The menu of a tab has the rows of the Mac app, and Move Tab to New Window and Close Other Tabs. Customize View has no Tab Buttons or Pane Buttons. The menus of a pane and a terminal also have rows that the Mac app keeps elsewhere, such as Copy Pane ID and Find…. Close Pane works on the only pane of a tab here, and closes the tab. A right click on a button of the toolbar opens the window menu of the desktop. The command palette takes the place of the menu bar. |

The Toolbar Layout setting puts the tabs above or below the panes, or in a sidebar on the left or right. The sidebar button shows and hides the sidebar in each layout. When the sidebar is open, the toolbar shows the name of the tab in place of the tabs.

## Behavior

| Behavior | Rex for Mac | rex-gnome |
| --- | --- | --- |
| New tab | Opens in the focused pane's directory, with no menu. | Same. |
| Close | Closes the pane. The last pane closes the tab, and the last tab ends the session. | Same. |
| Confirm before closing | Never, always, or only while a program there is working, waits for you, or has just finished. | Same, for a tab, a pane, a session, and the rows that close the others. The question names the program and what it reports. |
| Tab title | The window's label, or the program and directory when the label is the default. | Same. |
| Rename | In the palette, with a row that restores the default title. | Same. |
| Ownership | The app in use owns the blocks on screen, which sets their size and colors. | Claims the visible blocks when the window becomes active. |
| Wheel | Scrolls the history, or goes to a program that tracks the mouse. | Same, and sends arrow keys to a full-screen program that doesn't. A flick on a touchpad runs on in all three. |
| Status | Tabs show a working dot, a progress pie, and needs-attention dots and messages. Each status has its own choice of tab mark, notification, badge, and sound. | A spinner for working, a pie when the program says how far along it is, and a symbol each for a permission, a question, a sign-in, done, and an error. The message is in the tab's tooltip. Each status has its own choice of tab mark, notification, and sound. |
| Activity | A list of the programs that report a status, by session or by priority. In a sidebar layout it takes the place of the list. | Same, with a dot on its button when a program is blocked or failed. |
| Questions from scripts | `rex.ui.input` and `rex.ui.pick`, with icons, several choices, and typed text. | Same. Return ticks a row, and Ctrl+Return sends the ticked rows. |
| Key sequences | The keys that can follow show after the first key. | Same, in a card at the bottom of the window. |
| Find | Find, Find Next, and Find Previous. | A find bar over the pane's corner, with the same three actions. |
| Key bindings | From `init.lua`, with sequences and modes. Shortcuts can also be recorded in the app. | Same. Recorded shortcuts go to the server as the `overrides` layer. Recording a key that is in use asks first. On niri, that includes the keys that niri takes, which the app reads from niri's configuration file. |
| Remote Control | Off by default. Other clients can run the app's actions when it is on. | Same. |
| Hosts | Local, HTTPS, HTTP, and SSH, with prompts for passphrases and host keys. The app keeps its own list. | Same addresses, with the fallback for a bare host name and the account for a login server. An `ssh://` host uses the same helper of `rex` as the Mac app, and the app shows the questions of `ssh` in a dialog. With no `rex` on the machine, the app runs `ssh` itself, as its askpass program. The list is the local server's, which the `rex` command shares. With no local server, the app keeps its own. |
| Edit Host | A sheet with the URL, the name, the icon, and the port forwards of a host. Seven icons, such as Server and Cloud. | A dialog with the URL, the name, and the icon. The same seven icons by name, drawn with four pictures of the desktop. |
| Settings actions | An action for each setting, such as `client.setting.interface.toolbar.layout`. | 70 of the 88, with the same names and arguments. Use System Colors has an action of its own. |
| Dropped files | The app types their paths. | Same. For a terminal on another machine, it copies the files there first with `rex cp`. |
| Links | Links that open another app ask first, or always, or never. | Same, without the list of trusted links. |
| Links to the app | `rex://session/…` shows a session, and a tab and a pane of it. `rex://settings/…` opens Settings. `rex://pair?…` pairs the device with a server. | Same for sessions and Settings. The desktop gives the links to the app through its launcher. A pairing link shows a message. |
| Themes | 41 built in, and import from Ghostty and iTerm. The theme colors the window too. | 34 built in from open source themes, Ghostty theme files, and import from Ghostty and iTerm. The theme colors the window too. Rex's own themes are its artwork, so they are not included. |
| Zoom | The pane fills the tab. | Same. |
| Moving panes | A pane drags by its title, or from anywhere with Command, and a highlight shows where it goes. Escape cancels the drag. A pane also drops on a tab, or between two tabs to get its own. | The same, with Ctrl+Alt in place of Command, because many desktops take Super. The middle of another pane swaps the two, and an edge puts it on that side. Tabs in the sidebar take a pane too. Ctrl+Alt+Shift moves a floating pane from anywhere, as Control and Command do on the Mac. A small picture of the pane follows the pointer, above other windows. The drag is GTK's own, so the desktop draws the picture. The menu of a pane moves it to a new tab. |
| Motion | Panes move with a spring when they open, close, move, or zoom. The style is Snappy, Natural, or Off. | Same styles, with springs of its own. A pane has one size for the whole of a move, so its text is laid out once. A change of tab shows at once. The style is for panes only, and the sidebar slides as in other GNOME apps. |
| Smooth resizing | Text wraps anew in the frame in which a pane changes size. | Same. A copy of the terminal has the new size until the server's terminal has it too, so the program's output always goes to a terminal of the right size. |
| Cursor motion | The cursor can glide, and nine shaders can draw a trail behind it. | Same names. The trails are shapes that GTK draws, not shaders, and they look different. Smooth Movement has an action of its own here, `client.setting.terminal.cursor.smooth`. |
| Floating panes | Drawn over the layout. Can be moved, resized, and minimized into chips. | Same: moved by the header, resized by the right and bottom edges, minimized into chips. With Ctrl+Alt held, a mark shows where the pane docks. |

## Keys

On the Mac, app shortcuts use Command, so Control stays free for the terminal. Linux terminals use Control+Shift for the same reason. Where Ghostty has a Linux default, rex-gnome uses it, because a Rex client from Superlogical would most likely do the same.

| Action | Rex for Mac | rex-gnome |
| --- | --- | --- |
| Command palette | ⇧⌘P | Ctrl+Shift+P |
| Change session | ⌘K | Ctrl+Shift+K |
| New session | ⌘N | Ctrl+Shift+N |
| New tab | ⌘T | Ctrl+Shift+T |
| Next, previous tab | ⌃⇥, ⌃⇧⇥ | Ctrl+Tab, Ctrl+Shift+Tab, or Ctrl+Page Down, Ctrl+Page Up |
| Go to tab | ⌘1 – ⌘9 | Alt+1 – Alt+9 |
| Split right, down | ⌘D, ⇧⌘D | Ctrl+Shift+O, Ctrl+Shift+E |
| Move focus | ⌥⌘ + arrow | Ctrl+Alt + arrow |
| Zoom pane | ⇧⌘↩ | Ctrl+Shift+Enter |
| Close | ⌘W | Ctrl+Shift+W |
| Undo close | ⇧⌘T | Ctrl+Shift+Z |
| Split left, up | ⇧⌘←, ⇧⌘↑ | Ctrl+Alt+O, Ctrl+Alt+E |
| Split Pane Best Fit | ⌘↩ | Ctrl+Shift+D |
| Next, previous pane | ⌘], ⌘[ | Ctrl+Shift+], Ctrl+Shift+[ |
| Navigate back, forward | ⌥⌘[, ⌥⌘] | Ctrl+Alt+[, Ctrl+Alt+] |
| Find next, previous | ⌘G, ⇧⌘G | Ctrl+Shift+G, Ctrl+Shift+H |
| Toggle sidebar | ⌘/ | Ctrl+Shift+B |
| Find | ⌘F | Ctrl+Shift+F |
| Activity | ⌘. | Ctrl+Shift+A |
| Settings | ⌘, | Ctrl+comma |

Mac Shortcuts on Super is a setting that rex-gnome has of its own. It adds the Mac's keys with Super in place of Command. Its action is `client.setting.interface.keyboard_trackpad.super_shortcuts`. The Mac's Send Key bindings have no match, because Linux sends keys such as Ctrl+Left as they are.

## Colors

Merino, the default theme of Rex for Mac, uses GitHub's Primer colors for the terminal. The default themes of rex-gnome, in `theme.rs`, use the same values. The window colors are in `style.rs`.

| Role | Light | Dark |
| --- | --- | --- |
| Window, toolbar, sidebar | `#f6f7f9` | `#090d13` |
| Terminal background | `#ffffff` | `#0d1117` |
| Text | `#1f2328` | `#e6edf3` |
| Secondary text | `#696d71` | `#82878c` |
| Selected tab | `#fafbfc` | `#2c3034` |
| Focused pane border | `#d1d2d5` | `#31353b` |
| Highlighted palette row | `#0062f6` | `#1c63c7` |

## Not the same

- **Copy mode** uses Vim keys, as on the Mac. Ctrl+Shift+Space starts it.
- **The quick terminal** is a separate window that shows the session named `quick`. GNOME does not let apps use global keys. To get a key for it, bind `gapplication action io.github.grikomsn.RexGnome do "'client.quick_terminal.toggle'"` in Settings > Keyboard > Custom Shortcuts. Its settings are the host, its size, and whether it hides when it loses the keyboard.
- **Port forwarding** and **copying files to another machine** use the `rex` command, which Rex installs with its server.
- **Tab previews** show the last lines of text in the tab, not a picture.
- **Use System Colors** gives the window and the terminal backgrounds the colors of libadwaita. The Mac app has no such setting. Its action is `client.setting.interface.appearance.system_colors`. It is off by default.
- **Sounds** are the desktop's own, from its sound theme. They are off by default.
- **Program icons** are 17 symbolic icons for kinds of program. Rex's glyphs are its artwork, so they are not included.
- **Updates** come from the package manager, so the update actions of the Mac app are not here. The privacy permissions of the Mac app are not here either, because Linux does not need them.
- **Autobalance** makes every pane of the tab even. On the Mac, it keeps the dividers that you dragged.

## Not started

- Kitty graphics
- Quick Look previews of files. Links open in their own app.
- Round corners for selections
- The Glass interface style, and window transparency
- The place of in-app notifications, and a badge on the app's icon
- The list of trusted links, and the setting for clipboard reads
- The shell icon theme, and the extended theme palette
- The Developer section of Settings
- Show in Finder, Quick Look, and Look Up in the menu of a terminal
- The port forwards of a host in Edit Host. Forward Port… and Close Port Forward… are actions of their own.
- Pairing with a server from a `rex://pair` link

These settings of Rex for Mac have no `client.setting` action here: `developer.*`, `interface.app_icon.*`, `interface.appearance.style`, `interface.launch.show_window`, `interface.pane_padding.program_background`, `interface.tabs.shell_icon_theme`, `interface.window.window_width`, `notifications.activity.dock_badge`, `notifications.overview.position`, `terminal.advanced_fonts.synthesize`, `terminal.colors.display_p3`, `terminal.keyboard.option`, `terminal.selection.corners`, and `themes.*.extended_palette`.
