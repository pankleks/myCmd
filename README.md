# myCmd

![myCmd logo](src-tauri/icons/128x128.png)

myCmd is a keyboard-centric, two-panel file manager in the Norton / Total Commander tradition: two folder panels side by side, a command line, and every action one function key away. It is a cross-platform desktop app with a Rust backend ([Tauri](https://tauri.app/)) and a [Svelte](https://svelte.dev/) frontend.

![myCmd screenshot](docs/screenshot.png)

## Features

- Two file panels with full keyboard navigation (arrows, Home/End, PageUp/PageDown, Tab to switch, Shift+Tab to swap)
- Copy (F5), Move (F6), Rename (F2), New folder (F7), Delete to Recycle Bin/Trash (F8) or permanently (Shift+F8)
- Copy/cut/paste files between myCmd and other file managers using the system clipboard (Ctrl+C / Ctrl+X / Ctrl+V; Cmd on macOS). Explorer and Linux file-manager cut markers are recognized; Finder receives files as copies.
- Drag files and folders from a panel into other apps (file managers, editors, browsers, mail): drag a selected item to take the whole selection, or an unselected item to take only that item. Other apps receive them as copies; only local items can be dragged
- Right-click context menus for files and empty panel space, also available with Shift+F10 or the Menu key
- System actions for one local item: the classic Explorer menu and shell extensions in an isolated helper on Windows; native Open With and file-manager reveal actions on Linux; Open With, Reveal in Finder, and Get Info on macOS. macOS may ask for permission to control Finder. Finder extensions, Services, and Linux file-manager extensions are not embedded.
- View files (F3) and a toggleable preview pane (Shift+F3): rendered Markdown (including fenced `mermaid` diagrams), PDF with page navigation and zoom, 3D models that you can rotate, pan and zoom: STL (ASCII and binary) and 3MF (with colours and materials; packages are checked to unpack to at most 512 MiB), up to 128 MiB each; a 3MF model that is too large (or cannot be drawn) shows the largest picture saved in the file instead, syntax-highlighted code/text/JSON via Monaco, with search and match navigation
- Play tracker modules (MOD, S3M, XM, IT, up to 64 MiB) in F3 and the preview pane with the bundled libopenmpt player: Play/Pause, position, volume, animated level meters per channel, the current order/pattern/row, and the song title, message and sample/instrument names. F3 starts playing at once; the preview pane waits for Play. Text files with these extensions (for example Go's `go.mod`) open as text
- Browse images and 3D models (STL, 3MF) in F3 View: Up/Down (or Left/Right, Home/End) shows the previous/next image or model in the folder and moves the panel cursor with it; F3 again switches to a thumbnail grid of all images and models in the folder (arrows to move, Enter to open, F3 to go back). JPEG, PNG, GIF, WebP and BMP thumbnails are scaled down by the backend (sources up to 64 MiB / 64 million pixels); 3MF thumbnails use the picture the slicer saved in the file when there is one (not for FreeCAD exports, whose saved pictures are broken); other model thumbnails are drawn with WebGL, so each one reads the whole model
- Play local video files (MP4, M4V, MOV, WebM, MKV, OGV, AVI, MPEG, 3GP, WMV) in F3 and the preview pane with the system's video support, so which formats and codecs play depends on the platform (Linux needs the matching GStreamer plugins). The video is streamed to the player from a server on 127.0.0.1 that serves only files opened in the viewer, each under a random address, so seeking works without loading the file whole; Space plays/pauses, Left/Right jump 5 s, M mutes. F3 starts playing at once; the preview pane waits for Play. Videos on SFTP connections are not played
- View HEIC/HEIF still images in F3 and the preview pane using a bundled offline decoder; the primary image is shown, with the same 4 MiB / 16-million-pixel preview limits as other images
- Search (Alt+F7) by file/folder name glob, optionally by file content (UTF-8/UTF-16, binaries skipped); browse results while the search is still running
- Selection by glob (+/-), invert (\*), quick find by typing, directory-size calculation (Space)
- Browse inside archives and extract from them (F5)
- Compress selected files or folders to ZIP in the opposite panel (Alt+F5), with remembered Fast / Balanced / Smallest compression; symbolic links are skipped
- Built-in command line for the active folder, plus opening a system terminal there (Ctrl+T)
- Drive picker (Alt+F1 / Alt+F2), hidden-files toggle (Ctrl+H), file-list font sizing, resizable columns, Catppuccin file icons
- Disk usage (Alt+F9): size, used and free space of each disk, and after **Analyze** its 100 largest folders and 100 largest files; choosing one shows it in the active panel, ready to delete, and **Open in panel** lists all the found folders or files there at once. Other disks mounted inside are not counted; sparse and hard-linked files count as the space they really take (Linux, macOS), and a folder that holds little besides one subfolder is left out in favor of that subfolder
- Settings dialog (F9) and a shortcuts reference (F1)
- File properties (Alt+Enter): copy the full path, calculate folder size, inspect symbolic links, and edit Unix permissions or the Windows read-only attribute without recursive changes
- SFTP connections in either panel: SSH agent, private key, or password authentication; saved connection details without secrets; F5 uploads/downloads, remote rename, folder creation, and permanent deletion

## SFTP connections

Open **Connections…** in either panel's location dropdown. Enter the resolved hostname/IP, port, username, and optional absolute starting directory. Choose SSH agent, private key file (with optional passphrase), or password authentication. SSH config aliases, automatic key-file discovery, ProxyJump, and tunnels are not applied. Passwords and passphrases are never saved; saved connections do not reconnect automatically after restarting.

Server keys are checked against `~/.ssh/known_hosts` and `sftp_known_hosts` in myCmd's configuration directory. Unknown keys require explicit confirmation of their SHA-256 fingerprint. Verify the fingerprint with the server administrator first. Changed keys are blocked, not silently replaced.

Use **F5** to copy between one local panel and one SFTP panel. Transfers reuse progress, cancellation, and conflict handling. Files are written to temporary siblings before commit; source files are never deleted. An interrupted upload may leave a `.mycmd-*.part` file. Replacing an existing remote file uses a recoverable `.mycmd-*.backup` because SFTP v3 lacks a standard atomic replace operation. Errors identify backups that need manual recovery after reconnecting. Cancellation can take until the current network request times out.

Remote folders support **F7**, **F2**, and **F8** (permanent deletion with confirmation). Transfers reject symbolic links rather than following them; remote deletion removes the link itself. Folder and regular-file permissions and file modification times are preserved where supported (the owner always keeps write access to new folders), without ownership or special permission bits; files uploaded from Windows get 0644.

Remote Move, remote-to-remote copies, ZIP, search, editing, clipboard file export, and native system actions are not supported on SFTP locations. Use **Connections…** to disconnect or reconnect, and **Ctrl+R** to refresh remote listings.

## Install

Download the installer for your platform from [GitHub Releases](https://github.com/pankleks/myCmd/releases): MSI/NSIS for Windows x64, DEB/AppImage for Linux x64, DMG for macOS Apple Silicon.

Packages are currently unsigned. On macOS, after dragging myCmd to Applications, run once:

```sh
xattr -cr /Applications/myCmd.app
codesign --force --deep --sign - /Applications/myCmd.app
```

### Updates

**Settings (F9) → Updates** shows the installed version and asks GitHub for the latest published release (once when Settings opens, cached for an hour; **Check now** asks again). When a newer version exists, **View…** shows its release notes and a command to copy for this installation: DEB (`apt`), AppImage (replaces the running file), Windows installer (PowerShell) or macOS (DMG, including the `xattr`/`codesign` steps above). Nothing is downloaded or installed automatically. Development builds check only on **Check now**.

## Run from source

Requirements: Node.js 22.13+ and a stable Rust toolchain (see [docs/RELEASING.md](docs/RELEASING.md) for OS dependencies).

```sh
npm ci
npm run dev
```

Other useful commands: `npm test`, `npm run build`, `npm run tauri -- build --bundles dmg -- --locked` for a local macOS installer.

**Work in progress — things may not work.**
