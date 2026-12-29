# Changelog

## [0.2.29] - 2026-12-29

- Disk usage (Alt+F9) shows the size, used and free space of each disk, and finds its largest folders and files. Choosing one opens its folder in the active panel with the cursor on it; "Open in panel" lists all the found folders or files there, to select and delete several at once. The list is kept until myCmd closes, so you can delete something and come back.

## [0.2.28] - 2026-12-23

### Fixes

- Copying or moving several items with the same name, for example from search results, no longer loses items with "Overwrite" for all: myCmd asks again before replacing an item the same operation has just written.
- A settings file that cannot be read is kept as `config.json.corrupt` instead of being replaced by default settings. A file that breaks while myCmd runs is left alone, and settings are not saved until it is fixed.
- Deleting from a ZIP archive keeps its symbolic links and folder entries; links became text files before.
- SFTP: an unknown server key is shown on its own page with Back focused, so pressing Enter twice no longer trusts a key that was not visible.
- Closing the window during a file operation asks first; it used to stop the operation half way without a word.
- Copying, moving or deleting very large selections starts quickly instead of comparing every item with every other.
- Commands no longer hang when myCmd itself was started from a terminal (Linux, macOS).
- Windows: commands with quotes, such as `type "two words.txt"`, reach the shell as typed.
- Windows and macOS: F4 without a configured editor opens scripts and other runnable files in the system text editor (Notepad, TextEdit) instead of running them. To edit them elsewhere, set an editor in Settings.
- SFTP: logging in with the SSH agent offers all of its keys, not only the first one.
- SFTP: a second server at the same address on another port is no longer blocked as "key does not match".
- SFTP: a server known by one of its keys is recognized even when it prefers another. If it no longer offers a known type of key, the question about trusting it says so.
- The command field understands `cd`, `cd ~`, `cd ~/folder`, `cd 'My Folder'` and `cd My\ Folder` as a Unix shell does, and `~/folder` works in the location bar and as a destination.
- A relative destination such as `backup` starts at the folder of the copied items. For several items, or with a subfolder, it used to start at the folder myCmd was launched from.
- SFTP: Cancel and Esc stop a connection attempt; the dialog used to be locked until the network timed out. A cancelled attempt trusts no key and replaces no open connection.
- Opening a wrong path on a slow disk or server no longer pulls the panel back after you have gone elsewhere.
- A panel keeps refreshing after its folder was deleted or renamed and then created again, for example by a build.
- Extracting an archive with symbolic links extracts everything else and says how many links were left out. ZIP archives with links could not be extracted, and links in 7z archives became text files.
- A search or folder with only hidden files says so instead of "No matches found" or "This folder is empty".
- F9 no longer opens Settings during an operation, when its button is disabled.
- ZIP archives keep file dates and, on Linux and macOS, permissions such as the executable bit. Extracting ZIP and 7z archives restores them.
- A panel that refreshes itself no longer moves the cursor back or ignores keys such as F5 at that moment.
- After a failed or cancelled operation the remaining items stay selected, so it can be repeated.
- A name typed for one conflict is no longer kept for the next one.

### Performance

- Copying many small files is several times faster. New files are written to the disk together at the end; moves and overwrites still secure each file before the old one goes away.

### Interface

- All dialogs share one layout: title, scrolling content, and a button bar that stays visible in small windows. The buttons of Connections, Properties and Search could be cut off before.
- Messages and errors in dialogs appear next to the buttons, controls have one height, and paths use the monospace font everywhere.
- Disconnecting from an SFTP server no longer says "Connecting…".
- Enter confirms deleting to the Recycle Bin/Trash (F8). Permanent deletion still starts on Cancel.
- Folder sizing, commands and searches show the same green card with a Cancel button as file operations. Short ones no longer flash it.
- The function bar shows the Shift+F3 and Alt+Enter labels at the default window size.
- The preview pane title keeps its size when the file list font changes; the thumbnail grid has square corners like the rest.

## [0.2.27] - 2026-12-14

- A path pasted into the location bar whose file does not exist opens the folder, with nothing selected. A missing folder (or a path ending with `/` or `\`) still shows an error.

## [0.2.26] - 2026-12-14

- Pasting a full file path into a panel's location bar opens the file's folder with the cursor on the file, instead of failing. This works for local and SFTP paths.

## [0.2.25] - 2026-12-10

### Fixes

- Videos play on Linux. In 0.2.24 every video showed "This video format or codec cannot be played here", because the Linux video player (GStreamer) cannot read the app's own address scheme. Videos are now streamed from a server on 127.0.0.1 that serves only files opened in the viewer, each under a random address.

## [0.2.24] - 2026-12-10

### Videos in F3

- F3 and the preview pane (Shift+F3) play local video files (MP4, M4V, MOV, WebM, MKV, OGV, AVI, MPEG, 3GP, WMV) with the system's video support, so which formats and codecs play depends on the platform; on Linux they need the matching GStreamer plugins. A video that cannot be played offers Open in default app.
- Seeking streams from the file without reading it whole. Space plays or pauses, Left/Right jump 5 seconds and M mutes. F3 starts playing at once; the preview pane waits for Play.
- Videos on SFTP connections are not played.

### Drag files to other apps

- Drag files and folders from a panel into other apps, such as file managers, editors, browsers and mail, the same way as from the system file manager. Dragging a selected item takes the whole selection; dragging an unselected item takes only that item, and the selection stays as it was.
- Other apps receive the files as copies. Only local items can be dragged, not items on SFTP connections or inside archives.

## [0.2.23] - 2026-12-03

### Music modules

- F3 plays tracker modules (MOD, S3M, XM, IT) with libopenmpt: Play/Pause, position slider and volume, with the current order, pattern and row. Music starts at once in F3; the preview pane (Shift+F3) waits for Play.
- Animated level meters show each channel while the music plays.
- The viewer shows the song title, format, tracker, length, channels and patterns, the song message, and the instrument and sample names, where authors often write their greetings.
- Modules with several subsongs, common in demo music such as Second Reality's S3M files, play all of them one after another instead of only the first, which is often a short jingle.
- Text files with these extensions, such as Go's `go.mod`, still open as text.

## [0.2.22] - 2026-12-02

### 3D models in F3

- F3 shows STL and 3MF models in 3D: drag to rotate, right-drag to pan, scroll to zoom, with Wireframe and Reset view. The toolbar shows the size and the number of triangles. Works for local and SFTP files.
- 3MF models keep their colours and materials and show every part of the build.
- STL and 3MF files are part of the F3 gallery together with images: arrow keys move between them, and F3 shows the thumbnail grid.
- 3MF thumbnails use the picture the slicer saved in the file; STL models and 3MF files without a usable picture are drawn. FreeCAD exports save a broken picture, so their models are drawn instead.
- A 3MF model that is too large to show (over 128 MiB, or unpacking to more than 512 MiB) shows the largest picture saved in the file instead of an error.

## [0.2.21] - 2026-11-28

### Faster with large folders

- Sorting, Ctrl+H and refreshes in folders with 100,000 files take a fraction of a second instead of seconds.
- The F3 thumbnail grid shows only the visible rows, so folders with tens of thousands of images open at once; HEIC, AVIF and SVG thumbnails are cached.
- The F3 folder summary counts local folders in the backend instead of listing every subfolder.
- Copying many files into a watched folder no longer floods the app with change events.

### Fixes

- Deleting from an archive works when the archive contains unsafe member names outside the selection.
- Executable scripts with a `#!` line run with their own interpreter (for example bash) instead of `sh`.
- SFTP: folders with thousands of symbolic links list quickly (at most 200 links are resolved, with a warning); previews and thumbnails report "busy" during a transfer instead of waiting; an interrupted upload names the temporary file it may leave behind.

### Interface

- Better screen reader and keyboard support: PDF focus ring, sortable column headers, calmer progress announcements, focus back on "View…" after the update dialog.
- One text size and spacing scale and consistent dialog widths; error titles read "… failed".

## [0.2.20] - 2026-11-28

### Fixes

- A broken `config.json` no longer wipes all settings: it is kept as `config.json.corrupt`, the app says so at startup, and settings are written safely to disk.
- Windows: the command line and Ctrl+T run in the panel folder instead of `C:\Windows`; network (UNC) folders are refused with a clear message.
- Copying to USB sticks (FAT/exFAT) and network drives no longer fails when the target cannot keep file attributes or permissions.
- Rename and move work on NFS, sshfs and SMB mounts.
- Large searches no longer freeze the window; content search stops reading a file at the first match.
- Extracting archives no longer fills `/tmp` and writes the data twice.
- SFTP: servers known in `~/.ssh/known_hosts` by another key type are no longer blocked as "key changed"; reconnecting cannot freeze other SFTP actions; uploaded folders keep their permissions instead of becoming private; password connections reopen as password.
- Moving to the Trash, renaming and cross-drive moves no longer walk whole folder trees first; the progress bar is correct.
- A stalled network drive no longer freezes the window.
- macOS update command: the old app is removed only after the new copy succeeded.

### Interface

- The delete dialog names the items it deletes and says Recycle Bin on Windows, Trash elsewhere.
- Dialog buttons, fields and lists are clearly visible; one focus ring and one button style everywhere; Settings matches the other dialogs.
- F-keys, arrows, Tab and Esc keep working while typing a command.
- The conflict dialog: Enter renames, Overwrite is marked dangerous, and "apply to all" says what it does.
- A failed rename or new folder reopens its dialog with the typed name.
- Rename selects the name without its extension.
- F3 on a folder has a Close button; F3 works from the SFTP context menu.
- Empty folders and searches say so; search progress stays visible in the other panel.
- Hidden files are dimmed; pinned folders can be unpinned from the dropdown; saved SFTP connections can be forgotten.
- Function keys with Ctrl/Alt no longer run the plain action; PageUp/PageDown respect row spacing; the cursor stays in place after a delete.
- Markdown previews cannot add links or imitate app dialogs.
- Consistent wording ("folder", "pinned folder") and an accurate shortcuts list.

## [0.2.19] - 2026-11-27

- F3 View on an image: Up/Down (also Left/Right, Home/End) shows the previous or next image in the folder, and the panel cursor follows. Press F3 again for a thumbnail grid of all images in the folder; Enter opens the selected one.
- Settings → Updates shows the installed version and asks GitHub for a newer release. **View…** shows the release notes and a ready-to-copy update command for this installation (DEB, AppImage, Windows installer, macOS). Nothing is downloaded or installed automatically.

## [0.2.17] - 2026-11-22

- Remember the sort order per folder, including after a restart.
- Fix the file row spacing setting resetting to 0 after a restart.

## [0.2.16] - 2026-11-22

- Add a configurable file row spacing (0–20 px) in Settings → Appearance.
- Tell the user when ZIP compression skips symbolic links.
- Render Markdown previews in a time-limited worker so hostile files cannot freeze the app.

## [0.2.15] - 2026-11-03

- Add offline HEIC and HEIF image previews in F3 View and the preview pane.
- Keep file extensions when auto-renaming conflicting copies (`report (1).pdf`), locally and over SFTP.
- SFTP: remote folders containing unusable file names (non-Unicode or containing `\`) stay browsable; copy and delete name those files instead of failing silently.
- SFTP: refreshing a connection during a transfer reports "busy" instead of freezing the panel; reconnecting cannot replace a session mid-transfer.
- SFTP: a slow server no longer delays connecting to other servers.
- ZIP/7z extraction is no longer blocked by unsafe member names outside the selection.

## [0.2.14] - 2026-11-02

- Fix a Windows-only Clippy warning that blocked the 0.2.13 release.
- Include the SVG previews, SFTP previews, and remote favorites from 0.2.13.

## [0.2.13] - 2026-11-02

Not published because Windows Clippy failed.

- Add isolated SVG image previews.
- Enable F3 View and the preview pane for SFTP files, including text, Markdown, images, PDFs, and directory summaries, with existing preview size limits.
- Allow pinning SFTP folders as favorites and reconnecting saved connections when opening them.

## [0.2.12] - 2026-10-31

- Add custom names for pinned directories, with inline renaming and search by name or path.
- Add Alt+F5 ZIP compression to the opposite panel, with editable archive names, progress, cancellation, and overwrite confirmation. Symbolic links are skipped.
- Improve Markdown preview width and Mermaid diagram label readability.
- Fix ZIP test path comparisons on Windows and macOS, which blocked the 0.2.11 release.

## [0.2.11] - 2026-10-31

Not published because cross-platform ZIP tests failed.

- Add custom names for pinned directories, with inline renaming and search by name or path.
- Add Alt+F5 ZIP compression to the opposite panel, with editable archive names, progress, cancellation, and overwrite confirmation. Symbolic links are skipped.
- Improve Markdown preview width and Mermaid diagram label readability.

## [0.2.10] - 2026-10-25

- Render fenced Mermaid diagrams in Markdown previews, with isolated SVG images that fit the available width and readable source fallbacks for invalid diagrams.
- Update compatible npm dependencies and override Monaco's DOMPurify dependency with the patched version, clearing all reported npm audit vulnerabilities.

## [0.2.9] - 2026-10-18

- Fix case-only file and folder renames on Windows, such as `pgdev` to `pgDEV`, while preserving overwrite protection. Case-only renames on case-insensitive macOS filesystems remain unsupported.
- Fit PDF previews to the preview panel width by default.
- Sort pinned directories alphabetically in the location dropdown.
- Remove unused code and share cancellation and text-decoding logic.

## [0.2.8] - 2026-10-16

- Fix location dropdown entries not responding to clicks in WebKit-based builds by deciding whether focus left the picker from the focus target instead of the WebKit-reported active element.

## [0.2.7] - 2026-10-13

- Fix F5/F6 destinations containing only a filename to use the source file's directory instead of the application's working directory.
- Give F2 renames the same conflict resolution options as F5/F6: Skip, Rename, Overwrite, and Cancel.
- Fix location dropdown keyboard navigation after mouse input, including Linux/WebKit focus handling and visible selection.
- Use the Settings checkbox styling throughout the app.

## [0.2.6] - 2026-10-09

- Add highlighted search and match navigation in rendered Markdown previews.
- Enable search for code, text, JSON, and Markdown source views.
- Add optional recursive text-content search to the Alt+F7 dialog, supporting UTF-8 and UTF-16 files while skipping binary files.
- Allow F3 and the preview pane to view results while a search is still running.
- Standardize UI icons on Iconify with bundled Lucide icons.
