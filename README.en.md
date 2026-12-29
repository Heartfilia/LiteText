# LiteText

[简体中文](README.md) · **English**

**A lightweight, native text editor and read-only hex viewer for macOS, Windows, and Linux.**

Use LiteText to follow logs, edit drafts, format JSON and HTML, convert HTTP requests, or inspect binary files. It is built with Rust and egui and runs without a WebView.

[Download the latest release](https://github.com/Heartfilia/LiteText/releases/latest) · [Installation](#download-and-install) · [Quick start](#quick-start) · [Features](#feature-guide) · [Settings and storage](#settings-and-data-storage) · [Shortcuts](#keyboard-shortcuts) · [Updates](#in-app-updates) · [FAQ](#faq) · [Build from source](#build-from-source)

> This guide covers the `main` branch. For a released build, see the documentation at its version tag. Pushing to `main` does not publish a release. See the [roadmap](docs/ROADMAP.md) (in Chinese) for planned work and verification status.

## Overview

| Feature | What you can do |
| --- | --- |
| Tabs and windows | Reorder tabs, close several at once, reopen closed tabs, move tabs between windows, and restore sessions. |
| Text editing | Undo and redo, edit lines, jump to the next occurrence, toggle language-specific comments, change encodings, and review external changes. |
| Large files | Read and edit long documents using incremental line indexes and layout near the viewport. |
| Search | Find text or regular expressions, match whole words, replace within a selection, search tabs or folders, extract lines or capture groups, and jump to a line. |
| Logs and data | Follow and filter logs, highlight keywords, query JSONL with JSONPath, edit CSV and TSV tables, and export results. |
| Text processing | Deduplicate in order, count occurrences, sort, edit lines in bulk, convert naming styles, work with JSON, and compare with the clipboard. |
| Reading aids | Toggle word wrap, whitespace, matching selections, indent guides, five highlighter colors, and syntax highlighting, including logs. |
| Markdown | Edit source or rendered text, compare both views, display images, edit tables and code blocks, navigate headings, and export HTML. |
| Formatting and plugins | Format JSON, SQL, HTML, headers, and cookies from the menu, editor context menu, or command palette. |
| Conversions | Convert cURL to seven formats, parse URLs, use MD5, Base64, and URL encoding, adjust CJK spacing, and convert punctuation. |
| Hex viewer | Search for bytes or text, jump to offsets, select bytes, show ASCII and invisible characters, dim zeros, and inspect values. |
| Personalization | Choose English or Simplified Chinese, customize colors and shortcuts, adjust the workspace font, and browse 25 theme presets. |
| Multiple cursors and minimap | Drag columns, add individual cursors, edit multiple locations, and navigate with a translucent minimap covering up to about ten screenfuls. |
| Commands and diagnostics | Open the command palette with `Cmd/Ctrl+Shift+P`, inspect frame and processing times, and copy diagnostic reports. |
| Desktop integration | Drop files, pass paths on the command line, open files from Finder, and launch a terminal in the file's folder. Otty detection is available on all three platforms. |
| Storage and updates | Configure auto-save and session restore, check GitHub for updates, and confirm installation after verification. |

**Auto-save is off by default.** Recovery copies leave the original file untouched. If you enable **Auto-save local file changes**, editing, formatting, or converting line endings or encodings can write to the original after the idle interval. Auto-save pauses during IME composition and restarts the timer after confirmation or cancellation. Hex view is read-only.

IME preedit text appears as a preview. During composition, Backspace and Delete leave the selected text intact. Cancel to keep the original text, or confirm to insert at the current caret or replace the current selection. Confirm or cancel composition before using the Save shortcut.

## Download and install

Download packages from [GitHub Releases](https://github.com/Heartfilia/LiteText/releases). The examples use [v0.6.0](https://github.com/Heartfilia/LiteText/releases/tag/v0.6.0). Substitute the full tag of your download, including any suffix such as `-beta.3` or `-rc.1`. `amd64`, `x64`, and `x86_64` refer to the same 64-bit architecture used by Intel and AMD processors.

| Platform | Download | Installation |
| --- | --- | --- |
| macOS, Apple silicon (M series) | `LiteText-v0.6.0-macos-arm64.dmg` | Drag the app to Applications. |
| macOS, Intel | `LiteText-v0.6.0-macos-amd64.dmg` | Drag the app to Applications. |
| Windows AMD64 | `LiteText-v0.6.0-windows-amd64-setup.exe` or `LiteText-v0.6.0-windows-amd64-portable.exe` | Per-user installer (recommended) or portable executable. |
| Windows ARM64 | `LiteText-v0.6.0-windows-arm64-setup.exe` or `LiteText-v0.6.0-windows-arm64-portable.exe` | Per-user installer (recommended) or portable executable. |
| Linux AMD64 | `LiteText-v0.6.0-linux-amd64.zip` | Extract and run in a graphical desktop session. |

Starting with v0.5.0, releases include versioned packages and `SHA256SUMS`. [v0.4.0](https://github.com/Heartfilia/LiteText/releases/tag/v0.4.0) also provides copies under the older filenames. If your updater cannot find a newer release, install v0.4.0 first and check again, or install the latest version manually.

Older releases may lack Intel Mac packages or provide only a portable x64 build for Windows. Check the assets for the specific release. Linux ARM, deb, rpm, and AppImage packages are currently unavailable. Tags containing `beta` or `rc` identify prereleases.

### Verify your download

Download `SHA256SUMS` from the **same release** as the package. Compare the matching entry with the SHA-256 value printed by the appropriate command:

```sh
# macOS (replace arm64 with amd64 for Intel)
shasum -a 256 LiteText-v0.6.0-macos-arm64.dmg

# Linux
sha256sum LiteText-v0.6.0-linux-amd64.zip
```

In Windows PowerShell:

```powershell
Get-FileHash .\LiteText-v0.6.0-windows-amd64-setup.exe -Algorithm SHA256
```

A checksum verifies file integrity. It does not independently authenticate the publisher. Obtain both files from a trusted project release. If the values differ, stop and download the package again.

### macOS (Apple silicon and Intel)

Open **Apple menu → About This Mac**. Choose `arm64` for an Apple M-series chip or `amd64` for an Intel processor. The in-app updater matches the architecture of the running application.

1. Open the downloaded DMG.
2. Drag **LiteText.app** to **Applications**.
3. Eject the disk image and launch LiteText from Applications. Avoid running it from the DMG.

You can also launch the app or open a file from Terminal:

```sh
open "/Applications/LiteText.app"
open -a "/Applications/LiteText.app" "/path/to/example.jsonl"
```

#### If macOS blocks the first launch

The macOS package uses an ad hoc signature. **It has no Apple Developer ID signature or notarization.** Try right-clicking the app in Finder and choosing **Open**, or check **System Settings → Privacy & Security** for an option to allow it.

Only after confirming the release source and checksum, you can manually remove the download quarantine attribute from **this app alone**:

```sh
xattr -dr com.apple.quarantine "/Applications/LiteText.app"
open "/Applications/LiteText.app"
```

> This weakens the first-launch check for this app. It cannot notarize the app or repair a damaged download. Never run it on an unknown app, all of Applications, or a system directory. Leave Gatekeeper enabled. If you installed elsewhere, adjust the path. For permission errors, check the location and your access rights before considering `sudo`.

The DMG includes a Chinese help file named `安装后打开失败查看.txt`. LiteText never runs the command automatically.

### Windows AMD64 and ARM64

**Installer (recommended).** Check **Settings → System → About → System type**. Choose `amd64` for an x64 PC or `arm64` for an ARM PC. Run `LiteText-*-windows-*-setup.exe`. The default location is `%LOCALAPPDATA%\Programs\LiteText`, and installation requires no administrator privileges. You can select an empty folder and add a desktop shortcut or a file context menu entry. Launch from Start or a shortcut. Uninstalling through **Installed apps** leaves preferences and drafts in place.

**Moving from a portable copy.** Save your work, close all LiteText windows, run the installer, and open LiteText from Start. Check your settings and documents before removing the old EXE. The installer leaves the portable copy intact, so its old shortcut still launches the old version.

**Portable version.** Put `LiteText-*-windows-*-portable.exe` in a fixed folder you can write to and double-click it. Both editions accept files by drag and drop or as command-line arguments:

```powershell
.\LiteText-v0.6.0-windows-amd64-portable.exe "C:\work\example.log" "C:\work\config.json"
```

If SmartScreen or security software displays a warning, verify the source. Keep security software enabled. In-app updates require write access to the application folder and never request automatic elevation.

### Linux AMD64

Run these commands from your downloads directory:

```sh
mkdir -p "$HOME/.local/opt/litetext"
unzip LiteText-v0.6.0-linux-amd64.zip -d "$HOME/.local/opt/litetext"
chmod +x "$HOME/.local/opt/litetext/litetext"
"$HOME/.local/opt/litetext/litetext"

# Open one or more files
"$HOME/.local/opt/litetext/litetext" ./example.log ./config.json
```

LiteText requires an X11 or Wayland graphical session and OpenGL runtime libraries. A headless SSH session alone cannot display the window. Install any missing libraries using your distribution's package manager.

## Quick start

**Switch the interface to English:** Press `Cmd+,` on macOS or `Ctrl+,` on Windows and Linux. Under **系统设置 → 通用 → 语言** (System Settings → General → Language), choose **English**. The change takes effect immediately. Choose **简体中文** to switch back.

In this guide, `Cmd/Ctrl` means `Cmd` on macOS and `Ctrl` on Windows and Linux. Use `Option` for `Alt` on macOS.

1. **Open or create a document.** Click **Choose File…**, use the menu, drag a file into the window, or press `Cmd/Ctrl+O`. Press `Cmd/Ctrl+N` for a new draft.
2. **Edit and read.** Use the toolbar for wrapping, whitespace, highlighters, or find and replace. Middle-drag to create a column of cursors, or `Alt`-click to add individual cursors.
3. **Process text.** Open **Menu → Text processing** to search logs across tabs, extract matches, count duplicate lines, or compare with the clipboard. Formatting and conversion tools are also available under **Plugins** and in the editor context menu.
4. **Find a command.** Press `Cmd/Ctrl+Shift+P` and search for Save As, Go to line, settings, themes, Markdown views, plugins, or recent files. Use the arrow keys to select, `Enter` to run, and `Esc` to close.
5. **Save.** Press `Cmd/Ctrl+S`. Choose a location the first time you save a draft. Use `Cmd/Ctrl+Shift+S` or **Menu → Save As** for another location.
6. **Personalize.** Press `Cmd/Ctrl+,` to configure the language, theme, shortcuts, terminal, minimap, auto-save, and update proxy. LiteText applies changes immediately and saves preferences automatically.

## Feature guide

[Tabs and windows](#tabs-and-windows) · [Saving and history](#save-all-and-local-history) · [Editing and encodings](#editing-line-numbers-and-encodings) · [Multiple cursors](#multiple-cursors-and-column-editing) · [Text processing](#text-processing-and-cross-tab-log-search) · [Folder search](#find-in-folder) · [CSV / TSV](#csv-and-tsv-tables) · [Logs and data](#data-tools-and-navigation) · [JSON](#json-tree-and-structural-comparison) · [Find and replace](#find-replace-and-reading-aids) · [Minimap](#minimap-and-performance) · [Markdown](#markdown-workspace) · [Large files](#large-files-and-background-processing) · [Formatting](#formatting-and-text-conversion) · [cURL](#curl-conversion) · [Hex](#hex-view-and-data-inspector) · [Terminal](#open-a-terminal)

### Tabs and windows

**Opening files.** Select multiple files at once. If a path is already open in this window, LiteText activates its tab. On Windows, opening the same path again from Explorer or the command line brings the existing window and tab forward, preserving unsaved changes. LiteText also reuses a pending read. Only files that still need opening go to a new window. The existing window must support this feature.

If some files fail to open, the others continue loading. A summary lists failed paths and system errors when the queue finishes. **Retry failed** retries only those files and keeps your current tab selected. This applies to file dialogs, drag and drop, recent files, command-line paths, and requests from the operating system.

**Menu → Save As** starts with the current name and folder. A successful save associates the tab with the new path and updates recent files and recovery records. The original stays intact unless you chose its path. Text keeps its encoding, line endings, and undo history. Binary files are copied byte for byte. Canceling or failing leaves the original association intact. Overwriting an existing target requires confirmation. LiteText rejects a file already open as another tab's document in this window.

Right-click a tab for these actions:

- **Copy info** copies the filename, full path, or parent directory. Drafts have only a name. **New tab from selection** copies the selection into a new draft and leaves the source unchanged. Both actions work in all three layouts and on pinned tabs.
- **Editing options → Always on top** toggles the current window's position above others. You can also find it in the command palette.
- **Read-only mode** locks both panes of a text document. You can still select, copy, search, and scroll. Editing, saving, Save As, auto-save, and reloading are blocked. Existing edits remain, and closing the tab still prompts for unsaved changes. Turn off the lock before saving. The status bar indicates read-only mode.
- **Compare with last saved** shows the last opened or saved text on the left and the current document on the right. Refresh to take a new snapshot. External edits do not directly change the left side while the file is open. This requires a local text file. Each side is limited to 8 MiB and 200,000 lines.
- **Reload from disk** asks before discarding unsaved changes. LiteText reads, decodes, and indexes in the background using the last confirmed reading encoding. On success it clears marks, selection, and undo history, keeps language and view settings, and tries to return to the same logical line. Canceling or failing preserves the workspace and current tab. Unsaved encoding choices for the next save do not affect reloading. Drafts without a file cannot reload.

**Organizing tabs.** Choose Horizontal, Vertical, or Horizontal auto-expand in **System Settings → General → Tab bar layout**. Drag an unpinned tab to a gap or insertion line. Press `Esc` or release over the editor in the same window to cancel. Right-click to close other tabs, close tabs to the left or right, or open the containing folder.

- **Move between windows.** Drag an unpinned tab beyond the window and drop it on the desktop to create a window. Drop it on another LiteText window's tab bar or editor to append and activate it there. Moving the last tab closes the empty window. **Menu → New window** opens an independent blank window.
- **Transfer details.** Unsaved edits, encoding, and undo history move with the tab. The original tab stays until the destination accepts it. If the destination already has the file open, declines the transfer, or times out, the source tab stays put. Use the same recent LiteText version in both windows. Dropping into an existing window works on macOS, Windows, and Linux X11. Native Wayland cannot identify other target windows.
- **Pin tab / Unpin tab.** Pinned tabs use compact, centered labels about 48 px wide. Drafts show their number. Hover for the full title or path. The pinned area takes up to about 32% of the available width, capped at 240 px, and scrolls independently. Unpinning moves the tab to the end of the regular area and scrolls it into view without changing the active document or its edits. Pinning protects tabs from close gestures, shortcuts, and bulk close actions. Unpin first to close one. Window exit rules still apply.
- **Restoring tabs.** Session restore keeps tab order, pin state, and each tab's Markdown view, including pinned blank drafts. Draft metadata also retains manually selected highlighting languages. Reordering regular tabs leaves the pinned group alone.
- **Split a document.** Right-click a regular or pinned text tab and choose **Split → Top and bottom** or **Side by side**. Both panes edit the same text, with independent cursors, selections, and scrolling. They share saves and undo history. Drag the divider to resize or double-click to reset it. Click the direction icon on the tab or choose **Unsplit** to keep the last active pane. Layouts last for the current session. Markdown and hex views close the regular split. Markdown offers its own source/preview split. To edit different files side by side, use separate windows.
- **Closing tabs.** Under **System Settings → Controls → Close tabs with**, choose a close button, double-click (default), middle-click, or a combination of two. Double-click empty space at the end of the tab bar to create a tab when space permits.
- **Draft numbers.** LiteText reuses the lowest available number. Closing *Untitled 1* can free up 1 again. Regular files do not use draft numbers.
- **Reopen a closed tab** with `Cmd/Ctrl+Shift+T`, most recent first. Each window keeps up to 20 entries for the current run. Ordinary snapshots share a 32 MiB budget for text and bytes. For large, unmodified local files, LiteText remembers the path and applicable encoding, cursor, and view, then reads the latest disk version in the background. If already open, the existing tab takes focus. Retry after cancellation with the same shortcut. Large untitled or discarded edits have no full-text snapshot here.
- Closing a tab releases its undo history and editor caches. Reopening starts a fresh undo history. An open text comparison keeps both snapshots until you close the comparison panel. The system may keep some freed memory available for reuse.
- **Draft mirrors.** Under **System Settings → Scratch files**, open or change the default `drafts/` directory. LiteText writes a plain-text copy after about 0.6 seconds of inactivity and stores pin, language, and Markdown settings in `.litetext-drafts.json`. Unsaved changes to existing files have separate per-window recovery copies under `edits/`. **Recovery copies leave the original untouched.** Closing a tab, saving it, or undoing all edits can retire the associated mirror. Old edit mirrors containing text are not deleted solely because of age.

**Finder integration.** The macOS bundle registers text, logs, JSONL/NDJSON, and common source and configuration types. Use **Open With → LiteText** even while the app is running. LiteText leaves system defaults unchanged. To change the default for a file type, use **Get Info → Open with → LiteText → Change All** in Finder. Launch a replacement app once to refresh registration.

### Save all and local history

- **Menu → Save all** (`Cmd+Option+S` on macOS, `Ctrl+Alt+S` on Windows/Linux) saves modified text tabs in the current window, including pinned tabs. Choose a destination for each draft. LiteText skips read-only tabs, live logs, active input method compositions, reloads, and tabs modified after they entered the queue. It asks about detected disk conflicts. Canceling a save or overwrite stops the queue; completed saves remain in place.
- **Menu → Local history** is also available from a local text tab's context menu. History is off by default. Enable **Keep local history on save** here or in System Settings. After a successful manual save, Save all, or auto-save, LiteText records the new version and eligible previous contents. It skips adjacent duplicates. Save As records history under the destination path.
- Versions are grouped by path, newest first. **Compare with current** shows the differences from your current document. **Restore to new tab** creates an independent draft with the snapshot's encoding and line endings. It leaves the current tab and original file untouched.
- Snapshots are stored locally **in plain text**, with limits of 8 MiB per snapshot and 20 versions per path. Defaults are 30 days and 128 MiB total. Adjust retention or exclude sensitive folders. Retention runs when recording a version. Disabling history or excluding a folder leaves existing snapshots in place. Clearing one file's history or all history requires confirmation. A history error is reported separately from a successful file save.

### Editing, line numbers, and encodings

- **Auto-pairing.** Source editors pair `()`, `[]`, `{}`, and single and double quotes by default. Type an opening character to wrap a selection, type an existing closing character to skip it, or press Backspace inside an empty pair to remove both. Matching brackets are highlighted near the cursor. Large files restrict matching to the current layout segment. Toggle pairing per tab under **Editing options**.
- **Bookmarks.** Click the strip next to a line number or press `Cmd/Ctrl+F2`. Use `F2` and `Shift+F2` to cycle forward and backward. Clear bookmarks under **Editing options**. Bookmarks, read-only mode, and auto-pairing settings move with the tab and last for the current session.
- **Line editing.** Undo and redo, delete whole lines, and toggle comments according to the current language. Use `Tab` and `Shift+Tab` to indent and outdent multiple lines using the status bar's TAB setting. Each operation preserves selection direction and LF/CRLF and takes one undo. A selection ending at the start of the next line excludes that line. For a single line, `Tab` inserts or replaces text and `Shift+Tab` removes one indentation level.
- **Enter** inherits leading spaces and tabs before the insertion point. It adds no extra language-specific indentation. Pasting, search fields, and input method confirmation are unaffected.
- **Whole lines.** Double-click a word to place the caret at its end. Triple-click the text or click a line number to select a whole logical line, including any wrapped rows and the original LF or CRLF. The caret lands at the start of the next line, even for very long lines. On a final line without a line break, it stops at EOF. Drag over line numbers to select several lines.
- **Cut.** In the source editor, `Cmd/Ctrl+X` leaves the current line intact when nothing is selected. To cut a whole line, click its line number first or use Cut in the text area's context menu.
- **Join lines.** With no selection, press Backspace at the start of a line or Delete at the end of the preceding line. A CRLF pair counts as one line break. Undo restores the original line break.
- Double-clicking a word, selecting lines, selecting all (`Cmd/Ctrl+A` or the context menu), and copying keep both scroll positions. You can still scroll manually. Moving the caret with the arrow keys or jumping to a search result brings the destination into view.
- **Line numbers** are 1 pt smaller than the text and vertically centered. Their menu offers Copy, Cut, Paste, Select All, and Clear Contents. Right-clicking a line number directly and choosing Copy This Line copies just the text. Select the line first to include its line break. Cut and Clear Contents in this menu preserve the line breaks and support undo. In the text area, Copy and Cut use the selection or the current line.
- **Jump to Next Match** in the editor context menu uses the selection or the word under the pointer. It selects the next occurrence, places the cursor at its end, scrolls to it, and returns focus to the editor. It wraps at the end of the document. Right-click inside a selection to keep it or outside to move to another word. The action is disabled over whitespace or when there is no other occurrence.
- **Insert Current Time** uses your local time zone. Choose `YYYY-mm-dd`, `YYYY/mm/dd`, or `YYYY.mm.dd`, each with or without `HH:MM:SS`, ISO 8601 with an offset (for example `2026-11-19T14:30:00+08:00`), or Unix seconds. It replaces the selection or inserts at the cursor, moves to the end, and supports one-step undo. This works in source and Markdown editing views. On a rendered block it inserts at the end of the block.
- **Double-click selection** groups adjacent characters by type, separating Chinese and Latin text and excluding punctuation. A double-click selects a continuous run of Chinese characters.

**Fonts and display**

- Zoom text and hex workspaces from **10 to 32 pt** in 1 pt steps. Menus and settings keep their size. Drag or type a whole number under **System Settings → Workspace Font**. The zoom shortcuts use the same preference.
- Open **System Settings → Workspace Font** and select **Prose**, **Interface**, or **Code & HEX**. Plain text and rendered Markdown default to **Noto Serif**, the interface to **Inter**, and source text, line numbers, code blocks, and hex to **JetBrains Mono**. System fonts supply missing Chinese glyphs.
- Choose a font below the cards or search installed fonts by name. Filter prose and interface fonts by **Chinese support**. **Code & HEX** lists fixed-pitch candidates and checks character widths when applying a font. Changes apply immediately and persist. **Reset role** resets only the selected card. If a font is unavailable, that role falls back to its default and displays a warning.
- Upgrades retain saved role choices. If you previously chose a single installed workspace font, it becomes your prose font. Size, spacing, typing feel, and deletion effects remain independent.
- Background scanning reads font names, deduplicates families, favors English names, and hides private `.SF` fonts. On macOS the scan includes `/System/Library/AssetsV2`. Visible rows load and cache previews on demand.
- LiteText loads only the selected face from a font collection when possible. The preview cache holds up to four faces and 32 MiB of font data in total. If the whole file must be loaded, the limit is 128 MiB. Larger files fall back to the default font for that role.
- **Letter spacing** offers **Default** for native spacing and **Wide** for a small increase. Font size and line height stay the same. A two-line sample appears when space permits. Some table, tab, menu, and tool text also uses this setting. Hex, rendered Markdown, and split layouts have their own spacing rules.
- **Line spacing** offers **Compact**, **Default**, **Comfortable**, and **Wide**. These target 1.2, 1.4, 1.6, and 1.8 times the font size, with the native line height as a minimum and rounding to physical pixels. Default preserves the previous layout. The setting applies to plain text, source, large documents and both views of a split text document. Markdown Live render and Split view, tables, and hex keep their own row heights.
- Under **System Settings → Workspace Font → Typing feel**, choose **Classic** or **Smooth** (the default). Text appears immediately in both modes. Classic moves the caret instantly. With Smooth, the caret glides into place over about 80 ms. As you type Pinyin, backspace, or convert it to Chinese characters, the caret continues from its current position. The IME candidate window stays anchored to the actual insertion point. Changing the setting plays the sample once. Click the sample to replay it. This preference is saved independently of **Text deletion effects**.
- **Text deletion effects** is off by default. When enabled, a right-to-left erase animation follows a deletion in source view. The edit takes effect immediately.
- At 1× scaling, LiteText increases stroke contrast and draws short menu and tool labels at native pixel positions. Scaling follows the display. Try 15–16 pt if small Chinese characters are hard to read. Mixed Chinese, Latin, and numeric text is vertically aligned using the font, size, and display scale. On Windows, Microsoft YaHei is the preferred Chinese fallback, followed by available alternatives such as DengXian, SimHei, and SimSun.

**Status bar and line endings**

- The status bar shows encoding, language, and the logical line number or selection length. Click the file path to copy it. The indicator next to TAB shows `LF`, `CRLF`, or mixed endings.
- Enter uses the most common line ending, with LF for ties and new documents. Paste keeps the incoming line endings. Click the indicator to convert the entire document to LF or CRLF in one undoable operation. Auto-save applies. Session restore remembers your choice even for text without line breaks.
- **Show whitespace** draws `↵` for LF and adds a small `CR` above it for CRLF. Soft wraps have no marker. These symbols are display aids only.
- **Highlight matching selections** outlines identical text in visible lines. For example, selecting `bc` in `abcd` outlines other occurrences of `bc`. Scrolling updates matches. Clearing the selection removes them.
- **Indent guides** draws vertical lines through spaces, tabs, and blank lines, ending at the same or a shallower indentation level. In Markdown Split view, guides appear on the source side. Both this option and matching-selection highlighting are off by default and set per tab.

**Encodings**

LiteText detects UTF-8, UTF-8 with BOM, and UTF-16 LE/BE with BOM, and preserves the detected encoding on save. Click the encoding in the status bar to choose one of two actions. Available encodings also include GBK, GB18030, Big5, Shift_JIS, and Windows-1252. Select legacy encodings manually. If decoding would lose information, **Unknown / Lossy** appears and overwriting is blocked. Reopen with the correct encoding first.

- **Reopen with encoding** reads from disk after confirmation. A successful reload discards unsaved edits, selection, marks, and undo history. Background reading, decoding, and indexing must finish with a matching version before the tab changes. Failure or cancellation leaves the workspace intact. This requires a file on disk.
- **Convert save encoding** changes the encoding of the next save, **including auto-save**. It preserves text, line endings, selection, and text undo history. The encoding choice itself cannot be undone. LiteText checks all characters in the background and reports unrepresentable characters instead of substituting `?` or numeric references. The choice is restored with the tab.
- LiteText also checks that legacy encodings preserve the text when read back. For example, Shift_JIS would turn `¥` into a backslash. LiteText blocks that conversion or save. Use UTF-8 to preserve the character.
- **Byte order marks.** UTF-8 writes no BOM; UTF-8 BOM and both UTF-16 options write their corresponding marks. Reopening with a BOM variant requires the matching mark. UTF-16 without a BOM is unsupported. Choose UTF-8 BOM for a file that starts with one.

### Multiple cursors and column editing

- Press `Cmd/Ctrl+D` to select the current word, then repeat to add occurrences. You can also start with a selection. `Cmd/Ctrl+Shift+L` selects all matches. Type to replace them together, or press `Esc` to leave multiple selection mode.
- Use `Alt+↑/↓` to move lines and `Alt+Shift+↑/↓` to duplicate them. On macOS use `Option`. These actions are also in **Text processing → Select & navigate**.
- Middle-drag in a regular or large source editor to make a column of cursors. Small horizontal movements are ignored. Drag farther sideways to select a range on each line. Drag near the top or bottom to scroll. Middle-drag panning is disabled in this mode.
- `Alt`-click to add individual cursors anywhere. Type, paste, use Backspace or Delete, move with the arrow keys, or press Enter or Tab at all cursors. Column cursors are unavailable with word wrap, Markdown Live render or Split view, and hex view.
- Copy, cut, delete, and text conversion use the selection first. Edits support one-step undo and follow recovery and auto-save settings.

### Text processing and cross-tab log search

Open **Menu → Text processing**. The panel shows the current document, selection, and read-only status. Categories appear on the left in wide windows and across the top in narrow ones. In a tool, click the back arrow to return to its category or **×** to close it. Both actions stop any search or live log session in that tool.

Click **−** on the main panel to minimize it to a floating button near the bottom right of the editor. Drag the button to move it. Click it or reopen Text processing from the menu or command palette to restore your category and options. The tool uses the selection in the currently active tab.

| Category | Common tasks |
| --- | --- |
| Lines & case | Deduplicate, count, sort, change case or naming style, add prefixes or suffixes, and join lines. |
| Find & compare | Search across tabs or in a folder, compare two tabs, or compare with the clipboard. |
| JSON tools | Format, validate, copy fields, explore a tree, compare structures, and work with JSONPath or JSONL. |
| Logs & tables | Filter and follow logs, work with CSV and TSV tables, and convert timestamps. |
| Select & navigate | Select occurrences, move or duplicate lines, manage bookmarks, and navigate cursor history. |

**Example: count duplicate entries for one request across several logs.**

1. Open or paste the logs into separate tabs in one window. In **Advanced search**, enter `request_id=42`, select **Whole word** to exclude `request_id=420`, choose **All text tabs**, and click **Find all**. This searches the working copies, including unsaved edits. Double-click a result to jump to the source. You can cancel the search.
2. Choose **Matching lines → Extract to new tab**. To keep other requests instead, select **Non-matching lines**. You can also copy or export results. Searching and extracting leave the source tabs unchanged.
3. In the new tab, choose **Text processing → Lines & case → Count occurrences**. Each distinct line appears once, in first-seen order, preceded by its count and a tab. To keep just the lines, choose **Deduplicate**. Count before deduplicating, or every count will be 1.

Advanced search also supports the current document or selection, case-insensitive matching, and regular expressions. Replace all is limited to one document or selection. To extract just the request IDs, use `request_id=(\d+)`, select **Capture group**, and enter `1`. Group `0` returns the entire match. You can also enter a named group.

**Selection** uses the range you had when you clicked **Find all**. Jumping to a match leaves that range intact. Run the search again after editing or selecting a new range. The list previews the first 20,000 matches. Counts, extraction, and replacement cover every match. Extraction and replacement output is limited to 128 MiB. UTF-8 result exports cannot overwrite an open document in the current window.

Line, case, and JSON conversions use the text or line-number selection, or the entire document if nothing is selected. Each change takes one undo. Nonempty results stay selected so you can apply another tool without losing your place. Press `Esc` to leave column or multiple selection mode first. In Markdown, switch from Live render to Source or Split view. Auto-save applies to edits in local files.

- **Organize lines.** Comparisons are exact, including case and whitespace. **Duplicates only** keeps one copy of each repeated line. **Unique only** keeps lines that occur once. **Remove blank lines** also removes whitespace-only lines. Natural sort places `item2` before `item10`. Numeric sort compares whole lines as signed decimals and always puts non-numbers last. You can also reverse or number lines. Prefix, suffix, and join operations share a literal input field. An empty separator joins lines directly.
- **Case and naming.** Convert to uppercase, lowercase, title case, `camelCase`, `PascalCase`, `snake_case`, or `kebab-case`. For example, `XMLHttpRequest2_ID` becomes `xml_http_request2_id` in snake case.
- **JSON.** Formatting and minification preserve numeric literals, field order, and duplicate keys. Escape or unescape a JSON string, validate JSON, and jump to errors. Place the cursor on a key or value to copy the value or its path, such as `$.items[0]["a.b"]`.
- **Compare with the clipboard.** Capture the selection or document at the time you start the comparison. The view is read-only and leaves the editor untouched. Each side supports up to 8 MiB and 200,000 lines. System clipboard handling may normalize CRLF to LF, so use a different method for byte-for-byte verification.

### Find in folder

Press `Cmd/Ctrl+Shift+F` or choose **Menu → Text processing → Find & compare → Find in folder**. The first search starts in the current file's folder if available. Select a single line of text beforehand to prefill a literal search. Click Search or press Enter in the search field. You can cancel the background search at any time.

- **Example:** Search a log directory for `request_id=42`, include `*.log, *.jsonl`, and exclude `archive, *.bak`. Whole words, case-insensitive matching, regular expressions, and search history are available.
- Leave the include field empty for all files. Patterns are case-insensitive and support `*` and `?`. Patterns containing `/` are relative to the search root. `logs/**/*.log` includes logs at every depth under `logs`. By default, the search recurses into subdirectories, skips dotfiles, hidden dot directories, `node_modules`, and `target`, and skips symbolic links inside the search tree.
- Folder search reads **files on disk** in UTF-8 with or without a BOM, or UTF-16 with a BOM. The per-file limit is 32 MiB. Results include the skipped file count, the total match count, and a preview of the first 20,000 matches.
- Double-click to open the file and select a match. Search again if the disk file changes. If your working copy differs from the disk version, use **Advanced search → All text tabs** to search unsaved text.

### CSV and TSV tables

Files with a `.csv` or `.tsv` extension, regardless of case, open in Source view. Click the view icon to the right of the line ending indicator in the status bar and choose **Table** or **Source**. **Both views share the same working copy and undo history.** Double-click a row number to jump to the record's first source line.

- **Edit a cell.** Double-click it or press `F2` while selected. `Enter` commits and moves down. `Tab` commits and moves to the next cell. `Esc` cancels. Clicking another cell also commits the change. Navigate with the arrow keys and clear a cell with `Delete` or `Backspace`. Use `Cmd/Ctrl+Z` to undo, `Cmd/Ctrl+Shift+Z` to redo, and `Cmd/Ctrl+S` to save. Committed edits follow your auto-save setting.
- **Copy and paste.** Use `Cmd/Ctrl+C`, `Cmd/Ctrl+V`, or the context menu. A paste goes into one field. LiteText quotes delimiters, double quotes, and line breaks as required. Read-only tabs support viewing and copying. Edit headers, fields larger than 64 KiB, and records with uncertain field boundaries in Source view.
- **Select columns.** Click a header to select a column. `Cmd/Ctrl`-click to add or remove columns, or `Shift`-click for a range. **Copy columns** or `Cmd/Ctrl+C` copies visible results in their filtered and sorted order, with columns from left to right. `Esc` clears column selection. With no column or cell selected, choose **Copy all**.
- **Filter and sort.** Click the arrow next to a header, type a keyword, and press Enter or click Apply. A funnel marks filtered columns. Rows must match every active filter. Clear one filter from its menu or all filters from the toolbar. Rows that stop matching after an edit disappear from the results. Choose ascending, descending, or **Original order**. Filters and sorting affect display only. Each tab keeps them across view changes until you restart.
- **More** lets you filter across columns, adjust the delimiter and header option, refresh, extract to a new tab, or export. CSV defaults to delimiter detection and TSV to a tab. Extraction and export use selected columns, or all columns if none are selected. Whole-column copies, extractions, and exports use TSV without a header row. Fields containing tabs, line breaks, or double quotes are quoted.

### Data tools and navigation

Choose a category under **Menu → Text processing**, or find a tool with `Cmd/Ctrl+Shift+P`. Each window can open one separate data tool. Except for live log following, these tools analyze the active tab's **entire working copy**, including unsaved edits. Click a cell to preview or copy it. Double-click to jump to the record's first line. Refresh before navigating or extracting if the source or bookmarks have changed.

- **Filter logs.** Choose any combination of levels, include or exclude keywords, and optionally use regular expressions or ignore case. Click **Apply / refresh**. The first level word on each line determines its category. FATAL, CRITICAL, and ERR count as ERROR; TRACE counts as DEBUG. Level counts reflect the input before filtering.
- **Keyword highlighting.** In log filtering or live following, configure up to four literal keywords. Click a color swatch to change it. Case sensitivity is independent of filtering. Highlights update immediately without restarting the session or changing counts and exports.
- **Export.** Choose a destination for UTF-8 output. Logs and bookmarked lines retain their line endings. JSON and table tools export selected columns as TSV, skipping parse errors. Live logs export only retained results. Export refuses to overwrite documents open in the current window.
- **Follow log file.** Open a local UTF-8 file, with or without a BOM. The separate read-only view checks for appended data about every 400 ms. Scroll up to pause following and click **Latest** to resume. After changing filters, choose **Apply and restart**. LiteText rereads the file after truncation or rotation. Line numbers start at the beginning of the tracking session and counts include complete lines. While following, auto-save and automatic external reload pause for that tab. **Stop** retains current results. Closing or switching tools also ends the session.
- **JSONL extraction.** Each nonempty line is parsed separately. Keep the default path `$` to check syntax. To extract columns, enter one JSONPath per line, such as `$.id` and `$.name`, then run the query. Missing fields are blank. You can filter errors and double-click them to locate the source. Extraction skips invalid lines.
- **JSONPath query.** By default the root is the entire document, for example `$[?@.price > 15].name`. For a root array, you can query each element separately. A single path returns one row per match. Multiple paths align fields by record and combine multiple matches for a field into an array. Queries operate on parsed values, so duplicate keys and the original spelling of numbers may change.
- **CSV / TSV table.** See [CSV and TSV tables](#csv-and-tsv-tables). You can also analyze delimited text in an ordinary text tab using the standalone tool.
- **Convert timestamp.** Use the selection or enter Unix seconds, milliseconds, microseconds, RFC 3339, or `YYYY-MM-DD HH:MM:SS` with optional fractions. Automatic detection uses the digit count. Choose units manually for values near 1970. Interpret dates without a time zone as local time or UTC.
- **Bookmark list.** Double-click an entry to jump to it. **Extract bookmarked lines** creates a new tab in document order, keeping the original line endings.
- **Cursor history.** `Cmd/Ctrl+Alt+←` and `Cmd/Ctrl+Alt+→` move backward and forward across open text tabs. Each window retains the last 128 positions. You can change the bindings under **Controls → Keyboard Shortcuts**.

Snapshot analysis accepts up to 64 MiB of input. Results are limited to 500,000 rows, 2 million cells, and 64 MiB of content. CSV supports up to 512 columns. Live following starts with the last 2 MiB of the file, skips an initial partial line and individual lines over 2 MiB, and retains up to 20,000 recent matches within 8 MiB. Copy and extraction use only retained results.

### JSON tree and structural comparison

Open **Menu → Text processing → JSON tools** or use the command palette. Both tools read complete working copies in the background, including unsaved changes. Limits per side are 8 MiB, 200,000 nodes, and 128 levels of nesting. Refresh after editing before navigating to results.

- **JSON tree.** Click `+` or `−` to expand or collapse an object or array, or expand or collapse everything at once. Select a node to copy its path (such as `$.items[1].id`) or its original JSON value. Double-click to select the corresponding source. Duplicate keys are numbered in order of appearance; copied paths omit those numbers.
- **Compare JSON structure.** Choose two different text tabs and click **Compare / refresh**. Click a count to filter additions, deletions, or changes. Select a difference to copy the value or jump to its source on either side. Object field order is ignored. Duplicate keys are matched in order of occurrence and arrays by index. Strings are compared after decoding. Numeric spelling is preserved, so `1` and `1.0` appear as different values.

### Find, replace, and reading aids

- **Find and replace** supports literal text, regular expressions, case-insensitive matching, previous and next matches, single replacements, and Replace all. A single replacement selects the next occurrence and wraps at the end. Regular expression replacements support capture groups. Searches and counts run on demand to avoid rescanning on each keystroke.
- **Search panel.** The compact panel shows a search field, a count, and Go to line. Click the small arrow under the field to swap the lower row for replacement controls. The arrow reverses to collapse the row. Reopening the panel, switching tabs, or reopening after `Esc` restores the compact view. The replace shortcut opens the replacement field directly.
- **History.** Standard and advanced search share the current window's 20 most recent search or replacement entries, including options. Click an entry to reuse it. Use Advanced search for whole-word entries. You can clear history. It stays out of saved preferences, and entries over 4 KiB of combined search and replacement text are skipped.
- **Preview replacement…** in the standard panel previews the entire document. The regular Replace all button and shortcut still apply changes directly. For a selection, use **Advanced search → Selection → Find all → Preview…**. The preview shows the total and the first 200 changes with line numbers, original text, and replacements, up to 100 characters per snippet. Capture groups are expanded. Cancel to leave the source intact, or confirm to change the whole range in one undoable action. Search again after edits.
- **Markdown search.** In Live render and Split view, press Enter or click Next to locate a match, then repeat to advance. The view centers and highlights the match, including inside long code blocks. Live render tracks the current match separately. Split view navigates the source pane. Replacements update the Markdown source.
- **Go to line.** Press `Cmd/Ctrl+G`, enter a logical line number starting at 1, and press Enter or click the button. Zero, out-of-range values, and numbers that overflow are ignored. Word wrap leaves logical line numbers unchanged.
- **Highlighters.** Mark multiple selections in five colors, then clear one color or all marks. Marks are visual only and last for the current run.
- **Syntax highlighting.** Choose automatic detection or a language from the status bar. Languages are grouped A–Z, with other names under `#`. Automatic detection stays at the top. `.log` files default to Log highlighting for timestamps, numbers, strings, and common levels.
- **JSON folding.** Selecting JSON manually or by filename enables the folding gutter. Use `+` and `−` on multiline objects and arrays. For one-line JSON, use **Format JSON** first if you want to fold it. Switching languages expands the text. Folding preserves the source and saved output.
- Folding keeps the viewport and preceding line numbers stable. Near the end, the editor can leave space below the text to prevent an upward jump. Search, Go to line, and keyboard editing expand hidden content as needed. In JSON mode, right-click the line number of a multiline object or array to fold or expand all nodes at that depth across the document. Other depths and undo history stay intact. The normal line-number copy and clear actions remain available for other languages.

### Minimap and performance

Under **System Settings → Controls → Scrolling**, **Smooth** (default) eases wheel steps, reverses immediately, and follows precise trackpad input including system momentum. **Classic** keeps the previous scrolling behavior. **Scroll speed** adjusts the distance traveled per gesture from 50% to 200% in both modes. Click the percentage to reset to 100%. This applies to document editors, Markdown content and hex. Scrollbar and minimap drags and search jumps keep their usual positioning.

**Interface motion** controls transitions for tab selection and rearrangement, common buttons and menu rows, and some tool windows. It is on by default and independent of typing, deletion effects and scrolling.

The translucent minimap is available in regular source, large text, and hex views. Under **System Settings → General → Editor preview**, choose:

- **Dynamic** (default): hover over the visible right scrollbar to reveal the minimap. Drag inside it to navigate. It hides half a second after the pointer leaves both areas. It stays hidden when there is no vertical scrollbar.
- **Persistent:** keep it visible at all times.
- **Off:** disable it and reclaim the space. Older yes/no settings map to Persistent/Dynamic respectively.

For long documents, the minimap shows up to about ten screenfuls around the viewport to keep its position indicator usable. It reuses highlighting where possible. Markdown Live render and Split view have no minimap.

Under **System Settings → Diagnostic logs → Performance**, temporarily enable in-memory sampling to inspect frame times, the 95th percentile, editor, Markdown and minimap timings, and document size. Copy a report when needed. Sampling is off by default. See [Diagnostic logs](#diagnostic-logs) for how to enable the panel.

### Markdown workspace

Open a `.md` or `.markdown` file, or select Markdown as the language. Click the view icon beside the TAB and line ending controls in the status bar. All three views align Chinese characters, Latin letters, and numbers according to the font, size, and screen scale.

- **Source** starts as the default. It keeps line numbers, syntax highlighting, and source editing tools. LiteText remembers your last choice for new Markdown files.
- **Live render** displays formatted text without line numbers. Click a block to edit it in place. Headings stay centered and scale by level. Lists, quotes, code fences, rules, tables, and common inline styles are supported. Inline code and regular text use the same line height. Word wrap, whitespace, and highlighter controls are disabled here. Find and replace remains available.
- **Split view** puts editable source on the left and a read-only preview on the right. Headings, block heights, and blank lines align across panes. Scrolling either side moves both. Code blocks, tables, and HTML remain unwrapped in the preview. On narrow screens, scroll horizontally to see the full width. Extra space on the right keeps the last characters clear of the edge.

**Editing rendered Markdown**

- Click where you want the cursor. Edits immediately update the underlying source. Heading size, bold text, code backgrounds, and link styling remain visible. Paired formatting markers such as `#`, `**`, and inline code delimiters take no display space. Unclosed backticks remain visible while typing. The cursor and selection still track source positions.
- Enter continues lists and quotes, increments ordered lists, and inserts unchecked task markers (`[ ]`). Press Enter on an empty item to end the structure.
- Drag across rendered text to select within or across paragraphs, headings, lists, quotes, code blocks, and tables. Drag either way, scroll, and press `Cmd/Ctrl+C` to copy the displayed text without hidden markup. Inside an active editor, `Esc` returns to rendered view for cross-block selection. Context-menu Copy and Cut operate on the entire block's source.
- In a paragraph or heading, press `Cmd/Ctrl+B` for bold, `Cmd/Ctrl+I` for italics, `Cmd/Ctrl+Backtick` for inline code, or `Cmd/Ctrl+K` for a link template such as `[selection](https://)`. With no selection the cursor lands between paired markers. Shortcuts respect Unicode characters and pause during code editing and input method composition. Change, clear, or reset them under **Controls → Markdown live editing**. Conflicting bindings are highlighted and rejected until corrected or canceled.
- **Code fences.** At the start of a paragraph or on an empty line, type three backticks followed by a language (for example, ```` ```rust ````), then press Space or Enter. LiteText completes the fence and places the cursor on the blank code line. It hides the fence lines while editing and retains syntax colors. Click the language field just outside the lower-right corner of the block. Type a built-in name, extension, or alias such as `Python`, `py`, or `rust` to update the fence and highlighting immediately. Unknown or empty values use plain text. The field accepts one line, strips leading backticks and tildes, and displays `txt` when empty. The preview side of Split view shows a read-only label.
- **Block context menu.** Copy or cut a whole source block, including the following blank separator when cutting. Paste inserts clipboard text after the block. Insert a blank line before or after a block to start editing it immediately. To insert a table, choose the number of rows (including the header) and columns. GitHub-style alerts support Note, Tip, Important, Warning, and Caution, using markup such as `> [!NOTE]`. Insertions from the inline editor use the cursor; in rendered view they follow the selected block.

**Images and navigation**

- Standalone `![description](path)` lines and `<img src="...">` tags display PNG, JPEG, and BMP images in Live render and Split view. Images scale to the reading column. Relative paths start at the document's directory. **Remote images are off by default.** Enabling **System Settings → Markdown → Allow remote Markdown images** lets the preview send HTTP(S) requests to image hosts.
- The preview loads images near the viewport. Local decoding and downloads share up to three background tasks. Downloads are limited to 32 MiB each. The current preview caches up to 64 textures totaling 64 MiB. Scrolling back reuses recent images. When space runs low, the least recently viewed offscreen images go first. Missing, oversized, and failed images display a placeholder. Turning off remote images stops new requests. Requests already sent may finish or time out.
- **Outline.** Wide windows show a heading list on the right, indented by level. Click a heading to bring it to the top. Split view shows the outline when there are headings and at least 1,100 pt of available width. It tracks the current section and navigates both panes. The outline hides in narrow windows.

**Parsing and export**

- Native preview and HTML export use `pulldown-cmark` with CommonMark and UTF-8 source offsets, plus tables, strikethrough, and task lists. The parser handles nested lists and quotes, Setext headings, reference links, and standard code fences. The repository includes all 652 official CommonMark 0.31.2 examples and separate tests for extensions, source ranges, and preview behavior.
- **Native rendering limits.** Clicking a nested container opens its source as a unit at the block start. Nested tables retain a source grid without individual cell editing. Top-level tables allow cell edits. Ambiguous row structures, including unescaped pipes in code or inconsistent column counts, disable row and column insertion or deletion. Nesting deeper than 64 levels displays as source in the native view. Export processes the full event stream. Entity and code whitespace display may differ while editing. The link destination editor supports explicit inline links only.
- **Export Markdown as HTML** creates a standalone file with embedded styles. It escapes raw HTML, filters unsafe link targets, and substitutes image alt text. The exported page does not embed or fetch local or remote images.
- Footnotes and math are currently disabled. See the [Markdown extension plan](docs/markdown-extensions.md) (in Chinese).

### Large files and background processing

LiteText indexes text incrementally and lays out the area near the viewport. Large pastes can switch the editor to this mode. **File contents and indexes still require memory.** Very long lines, complex regular expressions, formatting, and very large edits can take time. Long lines may use plain colors to limit highlighting work.

- **Editing long logs.** LiteText updates line positions in pages as you type. Enter inherits the leading spaces and tabs before the start of a selection. Large pastes can replace a backward selection and undo in one step. With wrapping off and all folds expanded, each logical line maps directly to one display row.

- **Folded JSON.** The editor skips hidden text when highlighting and laying out visible lines, shares the fold index, and reuses unchanged display buffers. Select All and Copy keep folds closed. Copy includes any hidden source inside the selection. Editing and input method composition expand folds as needed. Saving always uses the full source.
- **Opening files.** Files load one at a time in the background. The bottom-right progress panel shows the current item, total, queue length, bytes read, and decoding or indexing activity. Skip the current file or cancel the queue. You can keep using the workspace. A later result leaves a tab you selected during loading in focus.
- **Disk changes.** Opening, reloading, and reopening with an encoding check the file before and after reading, after indexing, and before applying the result. A change, move, or replacement discards the result and offers retry or cancel. Checks use size, timestamps, and file identity (device and inode on Unix, volume serial number and file index on Windows). Timestamp precision and changes between checks limit what they can detect.
- **Large selections.** Selections use character positions in the whole document. Copying, cutting, deleting, replacing, or extending a selection to either end only requires layout near the viewport.
- **Search and replace.** At 256 KiB and above, forward and backward searches, counts, and replacements scan in the background. Workers prepare capture group substitutions, edits, output, and initial indexes. The editor checks document identity, revision, and search options before applying the result. You can cancel while editing is temporarily paused. Replace all takes one undo.
- Standard **Replace all** limits output to 128 MiB and also caps match metadata and line counts. LiteText checks the maximum possible size of regular expression substitutions before expanding them. If a limit is exceeded, the text stays intact. Try a smaller selection in Advanced search.
- **Batch line edits.** For text of at least 2 MiB and batches of more than 1,000 edits, a worker merges and indexes the output. Preparing edit lists and input snapshots, updating marks, allocating memory, and large undo operations can still take time on the UI thread.
- **Very long lines.** A notice appears when the editor pauses wrapping and lays out a UTF-8-safe segment of up to 64 KiB around the cursor. Full-document search, copying, and saving still use the complete text. Use line or document navigation and search to move around. Scrolling differs from full-line layout. Whitespace markers are hidden to avoid false line endings at segment boundaries.
- **Wrapping.** For large documents, each pass resumes at the first unfinished line with a layout budget of about 3 ms. A single line's layout cannot be interrupted. The editor estimates the scroll height while computing and corrects it at completion.
- **Startup.** After registering the window, LiteText merges saved sessions, decodes text, and prepares indexes in the background. It writes the merged private snapshot before retiring old snapshots. Editing pauses during restore. Closing the window waits for restore to finish.
- **Recovery.** Background workers wake the interface when a file or restored session is ready. Session format v2 usually records mirror paths. Inline fallback records use Base64 for binary data and saved file contents, and remain compatible with older numeric arrays. Restore prioritizes indexing the active large tab.
- **Memory use.** After opening or saving, the HEX preview and disk baseline share one immutable byte buffer. Edits update the preview separately. External file checks and large text saves compare disk contents in chunks, retaining a copy of the destination when needed for conflict resolution. See the [performance measurements](docs/PERFORMANCE.md) (in Chinese).
- **Saving.** Periodic disk checks and reload reads run in the background. When the text or saved file is at least 4 MiB, LiteText shows **Saving…** while a worker encodes the text, indexes lines, writes a temporary file, and checks disk contents. Before atomic replacement, LiteText rechecks the tab, revision, destination identity, and bytes. Changes to the contents stop the save even if the size and modification time match. Copying the snapshot, final verification and replacement, history, and recovery still take some time on the UI thread.
- **Continuing to type.** In the large text editor, a manual save writes the version you requested and keeps subsequent input marked as unsaved. Further saves queue up, combining repeat requests for the same tab and destination. Check the prompt if a queued revision, destination, or encoding changes. **Save and Close** continues with the remaining documents and pauses on cancellation, failure, or new edits.

Crossing 256 KiB during editing preserves existing undo history and cursor position. Use `Cmd+↑/↓` or `Ctrl+Home/End` to reach the document boundaries. Hold `Shift` to extend the selection.

### Formatting and text conversion

Tools that rewrite text use **the selection first**, or the entire active document if nothing is selected. You can undo each successful operation in one step. Errors leave the source unchanged. Auto-save applies to the result. Markdown export writes the entire document to the file you choose.

| Menu item | Behavior |
| --- | --- |
| Plugins → Format JSON | Preserves key order, numeric literals, and duplicate keys. Formatting the whole document switches highlighting to JSON. Formatting a selection keeps the current language. |
| Plugins → Format HTML | Indents with two spaces and preserves whitespace-sensitive content such as `pre`. It neither executes scripts nor reformats embedded JS or CSS separately. |
| Plugins → Format Header | Converts request or response headers to JSON, including HTTP start lines and HTTP/2 pseudo-headers. Repeated names become arrays. |
| Plugins → Format Cookie | Accepts Cookie strings, multiple Set-Cookie lines, browser JSON, and Netscape cookie jars. Repeated names become arrays. |
| Plugins → Format SQL | Uses the built-in `sqlformat` library to capitalize keywords and indent clauses such as JOIN and WHERE. Preserves strings and line ending style. |
| Menu → Export Markdown as HTML | Writes a standalone page with heading anchors, code blocks, tables, lists, quotes, and filtered links. Raw HTML is escaped. |
| Plugins → Parse cURL | Choose a target to generate code or an HTTP request. See [cURL conversion](#curl-conversion). |
| Whitespace | Trim leading or trailing whitespace and convert tabs to spaces or back. The status bar's TAB menu sets input to a tab, two spaces, or four spaces. |
| Text conversion → Text to MD5 | Computes a lowercase hex digest of UTF-8 bytes. Avoid MD5 for password storage or digital signatures. |
| Text conversion → Text to Base64 / Base64 to text | Uses standard Base64. Decoded bytes must be valid UTF-8. |
| Text conversion → urlencode / urldecode | Encodes a UTF-8 URL component. Space becomes `%20` and plus becomes `%2B`. Decoding preserves a literal `+`. |
| Text conversion → Parse URL | Converts one absolute URL to JSON with the base URL, scheme, host, port, path, query parameters, and fragment. |
| Text conversion → Space CJK and Latin | Adds spaces between Chinese, Japanese, or Korean text and ASCII letters or digits. Repeating the operation leaves existing spacing and line breaks intact. |
| Text conversion → Full-width / Half-width punctuation | Converts ASCII punctuation next to Chinese text to full-width forms or common full-width punctuation to ASCII. The converter tries to preserve URLs and code boundaries. |

Details and limits:

- HTML accepts attributes with balanced braces, such as `data-cost={"renderCost":"0.4"}`. Formatting runs synchronously, with limits of 32 MiB, 100,000 `<` markers, and 128 nesting levels per operation.
- Header names are case-insensitive. Colons inside values are preserved. Cookie values retain `=` and percent signs. Set-Cookie attributes stay separate from cookie names.
- **Parse URL** uses form semantics for query parameters: `+` means a space and `%2B` means a plus sign. Repeated parameters become arrays. The path and fragment stay encoded. For a literal `+`, use `urldecode` on the component itself.
- Invalid percent escapes, malformed Base64, non-UTF-8 output, and unsupported inputs produce an error and leave the source intact.

### cURL conversion

Conversion runs locally in Rust. You can generate all seven formats without installing Python or Node.js. To run generated code, install the corresponding runtime and dependencies.

| Target | Output |
| --- | --- |
| Python | `requests` |
| JavaScript | Browser `fetch` |
| Node.js | Native `fetch` in Node.js 18+ |
| Go | Standard library `net/http` |
| Rust | Blocking `reqwest` client |
| PHP | cURL extension |
| HTTP | HTTP/1.1 request text |

The implementation follows [curlconverter](https://github.com/curlconverter/curlconverter)'s approach of parsing a command into a request model and then generating output. LiteText implements a subset of cURL options in Rust.

- Use Bash/POSIX quoting, backslash line continuations, and a single HTTP or HTTPS URL.
- Supported options include `-X`, `-H`, `-b` with a cookie string, `-u` for basic authentication, User-Agent, Referer, `--data`, `--data-raw`, `--data-binary`, `--data-urlencode`, `--json`, `-G`, `-I`, and `-L`.
- The request body stays literal UTF-8 text. JSON bodies retain their original text representation.
- **Conversion never invokes a shell, sends a request, or reads `@file` or standard input.**
- Unsupported inputs such as multipart bodies, proxies, `--compressed`, dynamic shell expressions, and multiple requests produce an error. LiteText also rejects repeated headers it cannot represent faithfully and GET or HEAD bodies for `fetch`.
- Browser `fetch` remains subject to CORS, restricted headers, and cookie policies. **Remove cookies, tokens, and credentials before sharing generated code.**

### Hex view and Data Inspector

Binary files open in hex view automatically. For text files, switch between TXT and HEX to see the corresponding bytes.

- Select byte ranges, show or hide the ASCII column, change hex letter case, dim zero bytes, or display invisible characters.
- Press `Cmd/Ctrl+F` to search the bottom bar for bytes (`41 42`, `4142`, or `0x41 0x42`) or text. Text uses the current encoding, with UTF-8 for binary files or unknown encodings. Press `Enter` or `Shift+Enter` for the next or previous match. `Esc` cancels the search.
- Press `Cmd/Ctrl+G` to jump to a zero-based byte offset. `16` and `0x10` mean the same offset.
- **Data Inspector** shows the offset, selection length, a string preview, and integer and floating-point values starting at the first selected byte. Multibyte numbers use little-endian order. Double-click a long value to expand it or right-click to copy it. LiteText remembers the panel width.
- **Hex view is read-only.** After a text edit, the preview uses the selected encoding. If a character cannot be represented, LiteText hides the byte grid and inspector and shows a warning. The text remains available and saving reports the encoding error. Correct the characters or change the encoding to restore the preview. Untouched binary files and files with lossy decoding still show their original bytes.

### Open a terminal

Under **System Settings → Terminal**, enable **Show Open terminal in toolbar**. The button is hidden by default. With a document open, look near the find and view controls on the top toolbar.

- For a local file, the terminal starts in the containing folder. For a draft or detached copy, it starts in your home directory.
- Select a detected terminal, rescan, or enter the **path to the executable**. The field accepts a program path only.
- On macOS, LiteText detects apps such as Terminal, iTerm2, and Otty. The first launch may prompt for Automation permission. On Windows and Linux, LiteText searches `PATH` for supported executables such as Windows Terminal, PowerShell, WezTerm, Alacritty, and Otty.

## Settings and data storage

### Diagnostic logs

Diagnostics are hidden and recording is off by default.

1. Open **System Settings → App updates**. Click the **LiteText version number five times** in succession. Keep the interval between clicks at 1.5 seconds or less. Clicking another control resets the count.
2. Return to the settings home page and open **Diagnostic logs**. Unlocking the panel leaves recording off.
3. Select **Enable diagnostic recording**, reproduce the problem, then return and click **Copy all logs**. You can also clear the buffer or stop recording.

The panel stays unlocked for the current run. Restarting hides it and turns off recording. Closing and reopening settings during the same run preserves both choices. Old saved recording preferences are ignored.

Diagnostic entries live **only in process memory**. LiteText clears them on exit and does not write them to a log file or upload them. After stopping recording, you can still copy the current buffer. Each buffer holds up to 2,000 entries or 512 KiB. When it fills, the oldest entries are dropped and a notice appears.

Entries include time, version, platform, build type, selected actions such as pinning or folding JSON, summaries of I/O and plugin errors, rendering warnings, and rate-limited reports of frames over 100 ms. The recorder also summarizes egui widget ID conflicts. The unpinning conflict was fixed by deferring tab menu actions until both tab areas finish drawing. Slow frames can have other causes.

LiteText avoids recording document content, filenames, paths, network requests, proxy credentials, and terminal commands. It filters paths, URLs, and likely secrets from library messages. **Review logs before sharing them.** Recording cannot recover earlier events, and a crash can destroy the in-memory buffer.

### Settings that survive upgrades

Changes take effect immediately. LiteText saves preferences to **`~/.litetext/preferences.json`** on macOS and Linux or **`%USERPROFILE%\.litetext\preferences.json`** on Windows, about half a second after a change. It also flushes pending changes when you close settings, when the framework saves, and before installing an update.

| Category | Settings |
| --- | --- |
| Language | Simplified Chinese or English |
| Theme | Follow system, theme preset, syntax highlighting, and custom colors |
| Font | Prose, interface, and code & hex choices, installed faces (family, file path, and index), size (10–32 pt), spacing, typing feel, and deletion effects |
| Drafts | Custom directory for drafts and unsaved edit mirrors |
| TAB | Tab character, two spaces, or four spaces |
| Tabs | Layout and first-line draft titles |
| Markdown | Last selected view for new Markdown files (Source, Live render, or Split view) and permission to load remote images (off by default) |
| Terminal | Toolbar visibility, terminal choice, custom mode, and program path |
| Controls | Tab closing gestures, scrolling, scroll speed, interface motion, and custom or cleared shortcuts |
| Updates | GitHub update proxy setting and address |
| Startup and saving | Restore last session, auto-save local changes, local history, and retention. Auto-save and history default to off. |
| Preview and performance | Editor preview mode. Performance sampling lasts only for the current run. |
| Hex | Letter case, zero dimming, ASCII column, and invisible characters |
| Data Inspector | Panel width |

Theme choices include the system setting, Dark+, Light+, Darcula, IntelliJ Light, Monokai, Mariana, One Dark, and Nord. Customize text, backgrounds, selections, line numbers, syntax colors, and more.

On macOS and Windows 11, the native title bar follows the tab bar colors while retaining system controls and layout. Windows 10 uses the system's light or dark appearance.

**Keep the settings directory under the same user account** to retain preferences when replacing the app or EXE, updating in place, or reinstalling. Each window writes only the preferences it changed. Changes to different settings merge. For the same setting, the last successful save wins. There is no cloud sync.

### Data directories

**Shared settings:** `~/.litetext/` on macOS and Linux, or `%USERPROFILE%\.litetext\` on Windows. If you switch between versions, back up `preferences.json` and `preferences.compat.json` (when present) together.

| File | Contents |
| --- | --- |
| `preferences.json` | Editor preferences, excluding document bodies |
| `preferences.compat.json` | Keeps the settings v0.5.2 drops when rewriting preferences: font groups, line spacing, typing feel, scrolling mode and speed, interface motion, and Markdown remote images. A missing main file still resets preferences to defaults. |
| `window.json` | Window size and position |
| `last-settings.json` | Recent file paths and compatibility settings |

**Upgrades and resets.** [v0.5.2](https://github.com/Heartfilia/LiteText/releases/tag/v0.5.2) is the transition release. It copies missing settings from the application data directory into the shared settings directory. Later versions use only the shared settings directory and initialize defaults if `preferences.json` is missing. If you already migrated with v0.5.2, upgrade directly. If you skip that version when upgrading from v0.5.1 or earlier, copy the settings files you want from the application data directory below before your first launch.

**Application data:** keep this directory for drafts, session recovery, and local history.

| Platform | Application data directory |
| --- | --- |
| macOS | `~/Library/Application Support/LiteText/` |
| Windows | `%APPDATA%\LiteText\data\` |
| Linux | `${XDG_DATA_HOME}/litetext/` when `XDG_DATA_HOME` is absolute, otherwise `~/.local/share/litetext/` |

| File or directory | Purpose |
| --- | --- |
| `local-history/` | Optional snapshots organized by file path, independent of session restore and recently closed tabs |
| `windows/<window ID>/recovery/session.json` | Tab order, associated files, views, and mirror paths for one window. Kept after closing until sessions merge on the next launch. |
| `update-session.json` and `unresolved-*.json` in the same directory | Update handoff when regular restore is off, and records retained after incomplete recovery. These may contain plain text. |
| `recovery/session.json` | Session published by the last window to close normally. Merged with per-window snapshots on the next cold start. |
| `drafts/` or a custom folder | Plain-text drafts, unsaved edits to existing files under `edits/`, and metadata in `.litetext-drafts.json` |
| `LiteText Draft Backups/migration-*/` under the drafts folder | Original draft files and a `.litetext-migration.json` record for each migration. These backups contain plain text. Older versions skip these subfolders on startup. |
| `app.ron`, `initial-settings.json`, and lock files under `windows/<window ID>/` | Private window state, new window initialization, and coordination between windows |

Recent Files stores up to ten paths without document contents. Highlighter marks, undo history, temporary selections, and search state are not long-term preferences.

### Cache, recovery, and closing windows

Recovery covers open tabs, including background tabs.

- With session restore enabled, LiteText attempts a backup roughly every five seconds and saves relevant state on normal close and update handoff. A crash can lose input since the last successful backup.
- LiteText continues checking for external file changes while idle and skips unnecessary redraws when files are unchanged. Incoming tabs use system directory notifications where available, with polling as a fallback.
- Drafts and unsaved edits normally use mirror files. The session records paths to those copies. Unmodified files are read from disk when restored. If a mirror cannot be written or an edit exceeds the mirror limit, the session can store an inline copy.
- If a pinned file with no unsaved edits is unreadable at startup, the tab keeps its original path and shows **File unavailable**. LiteText retries automatically when access returns. You can also click **Retry**. Editing, saving, and moving the tab to another window are disabled until the file loads. To remove the tab, unpin it and close it.
- Closing or discarding a tab updates recovery records. `Cmd/Ctrl+Shift+T` uses separate, temporary history in the current window. Local file history has its own retention policy.
- Periodic snapshots copy up to 1 MiB per frame. LiteText checks tabs and revisions, serializes the snapshot to a temporary file in the background, then checks again before publishing. Stale results are discarded. Continuous editing can delay a backup. Allocation, final replacement, and some checks still run synchronously. Closing tabs, saving, and exiting use synchronous recovery operations.
- If other windows remain open, closing a window prompts you to save, discard, or cancel for modified local files. When closing several tabs, check the count and scroll through the names and paths of unsaved documents.
- Turning off **Restore last session** skips previous tabs on normal launches and preserves the previous snapshot and the mirrors it references. New and modified untitled drafts use separate mirrors. Even the last window prompts for modified local files and drafts without a reliable mirror. To move a modified local file to such a window, save it first or enable session restore in the destination. Otherwise the tab stays in the source window.
- In-app updates create a one-time snapshot for each updating window with restore disabled. The new version waits for the installer to confirm success before removing the snapshot. On timeout or failure it remains available for rollback.
- If switching draft folders fails, a window with session restore enabled tries to store the latest text directly in the session. LiteText checks mirror identity and contents before replacement and on exit. If a mirror is busy at startup, LiteText retries briefly, retains the reference and displays a warning if needed. Close other windows normally and restart to retry.
- Drafts named `.env`, `sample.tmp`, or `session.json` keep their tab titles and use safe mirror filenames. When you turn session restore back on, LiteText can find them through the draft index. Folder scanning alone can recover up to 64 MiB per draft. Use **Save As** for larger drafts before closing. A leading `U+FEFF` in draft text is preserved. Opening a local file still uses its encoding to interpret the BOM.
- Periodic mirror encoding, fingerprinting, and temporary writes run in the background. Restore checks file identity and content fingerprints. A replaced or damaged mirror can open as a separate **Unverified** copy. Review it before saving. Legacy records without mirror fingerprints also have write restrictions. An **Untitled** filename alone never gives LiteText permission to delete a file.
- Release and Debug builds share the workspace, settings, and drafts folder. When switching between v0.5.2 and a newer build, LiteText checks the session, draft index, and text to identify duplicate drafts from migration. It keeps the active copy when titles, text, and tab properties match. v0.5.2 sometimes gave a reopened draft a new number. LiteText archives verified old mirrors to keep v0.5.2 from reopening them again. Tabs that already have different numbers stay separate even when their text matches, as do different revisions and documents linked to real files.
- Drafts created in separate legacy windows stay separate even when their titles and text match. A temporary `.litetext-rewrite-*.json` record beside a mirror lets LiteText verify its identity and contents after an interrupted update. After clearing, closing, saving under a new name, or reloading a tab, LiteText keeps the previous session's mirror until the replacement session is saved.
- For the first migration, close other LiteText windows normally and start the newer build with session restore enabled. Once the new session and draft index have both been saved, LiteText moves verified originals into the backup folder above under their original names. Changed, unverified, or still-referenced files stay in place. To recover older text, copy the backup outside the drafts folder before opening it. If prompted to review a draft, keep the original file and `unresolved-*.json`. A recovery record may contain only a path to the text.
- If a mirror disappears or is replaced, LiteText tries to back up the text still in the editor. If a mirror is unreadable at startup and there is no inline copy, LiteText warns you and tries to retain the recovery record. A path alone cannot recover missing text.
- With restore enabled, the next cold start merges retained tabs and crash snapshots from exited windows. The last window to close supplies the active tab. LiteText writes the new private snapshot before retiring recognized snapshots and empty directories from previous windows. Running windows keep their state.
- If different working copies share a path, only one tab stays linked to the original. Save the other edits from tabs marked **Recovered** to separate files.
- Confirming a reload discards unsaved edits and undo history after a successful read. Failed reads or decoding leave the current workspace intact. Reloading no longer creates a separate archive. Recovery and window maintenance remove recognized legacy `before-reload-<id>-<timestamp>.json` archives.
- Cleanup leaves unknown or damaged records and symbolic link targets alone. Preferences and update rollback files are separate from tab history. Deleting or replacing a file does not securely erase its contents.
- **System Settings → Cache & recovery → Check unused items** checks session references and file use. Cleanup stops if another window is active or the check is incomplete. Eligible items are orphaned edit mirrors and stale locks whose content files are missing. LiteText rechecks selected items after confirmation, then moves them into `.litetext-quarantine` under the drafts directory. The manifest records the original paths for manual recovery. Quarantine retains the files and uses disk space.

Recovery records are local plain text. Protect the entire data directory when editing sensitive documents. Keep independent backups of important files. Close all LiteText windows before copying profile or data directories, and avoid deleting recovery files while LiteText is running.

### External file changes

LiteText checks for external changes, moves, deletions, and read failures. When a conflict appears, you can choose:

- **Reload disk version:** replace the working copy after a successful read and decode. This discards unsaved edits.
- **Keep working copy:** keep the text and path and pause auto-save for this file. Review the disk version before confirming an overwrite, or use Save As to choose a different path.

When restoring unsaved edits, LiteText compares the disk file with the original bytes or their SHA-256 fingerprint. If the file changed or an older record lacks a verifiable baseline, auto-save pauses for that file. Overwriting requires confirmation. A further change to the target stops the write. Use Save As to keep both versions.

Save, Save As, and export check documents and mirrors in the current window and other running LiteText windows. Retry later if another window is restoring or its file use cannot be verified. Windows exchange fingerprints of paths and file identities via `open-paths-v1`. Markdown HTML export also uses a temporary file and atomic replacement. Back up important documents separately.

v0.5.2 has no live list of open paths. While it is running, newer builds check its session records and allow manual saves of checked originals and new Save As or export destinations. Auto-save pauses and overwriting existing files through Save As or export is restricted. Avoid editing one file in both builds: recently opened files may be missing from the older window's session.

If saving fails, choose **Retry**, **Save As**, or **Cancel**. The action stays tied to the document that failed even if you switch tabs. A retry rechecks the destination and keeps the current permissions and encoding. For characters the selected encoding cannot represent, cancel and select a suitable save encoding. For unknown or lossy decoding, reopen with the correct encoding first. Pending save failures and reload decisions block normal window closure.

## Keyboard shortcuts

These are the default bindings. Under **System Settings → Controls → Keyboard Shortcuts**, click a binding to record a new one, press `Delete` to clear it, or `Esc` to cancel. **Reset shortcuts** restores only key bindings. Search the command palette for “Controls” or “Keyboard shortcuts” to open this page. Hex controls remain available in hex view.

On the same page, **Close tabs with** lets you choose double-click (default), middle-click, the close button, or a combination of two. Changes apply immediately and leave pinned tabs protected.

| Action | macOS | Windows / Linux |
| --- | --- | --- |
| New / Open / Save | `Cmd+N` / `Cmd+O` / `Cmd+S` | `Ctrl+N` / `Ctrl+O` / `Ctrl+S` |
| Save As | `Cmd+Shift+S` | `Ctrl+Shift+S` |
| Save all | `Cmd+Option+S` | `Ctrl+Alt+S` |
| Close current tab | `Cmd+W` | `Ctrl+W` |
| Reopen closed tab | `Cmd+Shift+T` | `Ctrl+Shift+T` |
| Next / previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Undo / redo | `Cmd+Z` / `Cmd+Shift+Z` | `Ctrl+Z` / `Ctrl+Shift+Z` |
| Cut / copy / paste / select all | `Cmd+X/C/V/A` | `Ctrl+X/C/V/A` |
| Delete line | `Cmd+Backspace` | `Ctrl+Y` |
| Add next occurrence / select all matches | `Cmd+D` / `Cmd+Shift+L` | `Ctrl+D` / `Ctrl+Shift+L` |
| Move lines up / down | `Option+↑/↓` | `Alt+↑/↓` |
| Duplicate lines above / below | `Option+Shift+↑/↓` | `Alt+Shift+↑/↓` |
| Toggle comment | `Cmd+/` | `Ctrl+/` |
| Indent / outdent selected lines | `Tab` / `Shift+Tab` | `Tab` / `Shift+Tab` |
| Find | `Cmd+F` | `Ctrl+F` |
| Find in folder | `Cmd+Shift+F` | `Ctrl+Shift+F` |
| Go to line | `Cmd+G` | `Ctrl+G` |
| Focus replacement field | `Cmd+Option+F` | `Ctrl+Alt+F` |
| Next / previous match | `F3` / `Shift+F3` | `F3` / `Shift+F3` |
| Replace current match | `Cmd+Option+Enter` | `Ctrl+Alt+Enter` |
| Replace all | `Cmd+Option+Shift+Enter` | `Ctrl+Alt+Shift+Enter` |
| Count matches | `Cmd+Option+K` | `Ctrl+Alt+K` |
| Zoom workspace in / out | `Cmd++` / `Cmd+-` | `Ctrl++` / `Ctrl+-` |
| System Settings | `Cmd+,` | `Ctrl+,` |

`Cmd/Ctrl+=` also zooms in. Some laptops require `Fn` with `F3`. Editing and search commands depend on the active view and keyboard focus.

## In-app updates

**Installation requires your confirmation.**

1. Go to **System Settings → App updates**. Enable the update proxy and enter its address if needed.
2. Click **Check updates**.
3. When a newer compatible release appears, click **Download update**.
4. After the download, SHA-256 check, and version check succeed, save important work and close other LiteText windows.
5. Click **Install and restart**. LiteText saves preferences and recovery state. A separate helper waits for the old process to exit and installs the update. If the new version fails to confirm startup, the helper attempts a rollback.

| Running build | Update channel |
| --- | --- |
| Stable | Stable releases only |
| Prerelease, including beta and rc builds | Prereleases and stable releases |
| Local `dev` build | Checks both channels but leaves the development executable in place |

The proxy supports HTTP(S) and SOCKS5 addresses such as `http://127.0.0.1:7890` and `socks5h://127.0.0.1:1080`. GitHub mirror prefixes are unsupported. This setting applies **only to GitHub update checks and downloads**. With it disabled, the updater connects directly and ignores environment proxy settings. The address is saved in plain text. Avoid including credentials.

- The application directory must be writable. The updater does not elevate privileges. On macOS, move the app out of the DMG or an App Translocation location before updating.
- Version discovery uses the `releases.atom` feed, avoiding GitHub REST API rate limits. The app contains no GitHub token. Update locks and staging directories such as `.litetext-update.lock` and `.litetext-stage-*` live under `~/.litetext/`, leaving the program's folder clear.
- On Windows, the installed edition starts the new version in its own directory, switches the launcher after startup confirmation, and cleans up marked older versions. The portable edition updates its existing EXE in place. Both wait for the helper to be ready before exiting and try to reopen the old version if startup fails.
- For an incomplete Windows update, reopen **System Settings → App updates** to see the result. In PowerShell, use `notepad "$env:USERPROFILE\.litetext\update-install.log"` to inspect the installation log. Avoid running Setup and the in-app updater at the same time.
- After an update, wait for workspace recovery to finish before typing. When the new helper receives a recovery signal, it extends the startup deadline from 45 seconds to a maximum of three minutes in total. Updates started from v0.5.2 still use its 45-second deadline. If the installer does not confirm completion, keep the recovery files and check the running version and your unsaved tabs.
- Older updaters that recognize only ZIP packages require one manual upgrade. Subsequent updates use the appropriate DMG, EXE, or ZIP.
- If the selected channel has no compatible release with a full set of assets for your platform, LiteText reports that no update is available. Network, permission, and GitHub errors are reported separately.
- After a successful update, LiteText attempts to remove the program backup and staging files. macOS also checks for identifiable older LiteText backups. A failed update retains rollback and diagnostic files. The update lock, check history, and installation log remain.
- Use your package manager for installations it manages. Upgrades, rollback, and permissions still need verification on the target platform.

See [Releases and in-app updates](docs/RELEASING.md) (in Chinese) for implementation and verification details.

## FAQ

### Why does macOS ask for access to Downloads again after an upgrade?

macOS manages folder permissions separately from LiteText preferences. With the current ad hoc signature, replacing the app or launching a different copy may prompt for permission again. Launch consistently from `/Applications/LiteText.app` and check **System Settings → Privacy & Security → Files and Folders**.

`xattr` only changes the download quarantine attribute. It cannot grant folder access. There is no need to repeat the command, reset privacy permissions, or enable Full Disk Access for this issue.

### How does recovery differ from auto-save?

**Recovery** writes a copy of your edits to draft files or a session record. A green dot means LiteText recorded a backup for the current revision. It does **not** mean the original file was saved. Yellow means a backup is pending. Gray means none is needed.

**Auto-save** writes to the original file. Under **System Settings → Auto-save local file changes**, choose Off (default), 1 second, 3 seconds, or 10 seconds. Each local text tab has its own idle timer, including background tabs. Auto-save pauses during close confirmation and encoding decisions. It never opens Save As for drafts. Detected external changes pause automatic writes for that file. For temporary edits, turn off auto-save or copy the text into a new draft.

### Why are draft numbers reused?

The numbers identify drafts in the current window. Closing a draft frees its number. The number says nothing about the number of cached files. Switching tabs keeps background tabs open.

### Where is the terminal button?

It is hidden by default. Enable **Show Open terminal in toolbar** in System Settings and open a document. When using a custom terminal, enter just the program path. See [Open a terminal](#open-a-terminal).

### Do formatting and cURL conversion upload my text?

No. These operations run locally. The cURL converter leaves generated requests unexecuted. The updater contacts GitHub. Markdown Live render and Split view request HTTP(S) images only if you enable **Allow remote Markdown images**. Clicking a repository link opens your browser. Protect credentials in generated code and sensitive text in local recovery files.

### What is outside the current scope?

LiteText has no project-wide language server, debugger, binary editing, or cloud sync. cURL support covers a subset of options. Syntax highlighting does not perform semantic analysis. Very large files and expensive operations can still cause pauses.

## Build from source

### Prerequisites

- Install a recent stable Rust toolchain and Cargo. Release CI uses the current stable toolchain. The project has no declared minimum supported Rust version (MSRV).
- **macOS:** Xcode Command Line Tools.
- **Windows:** the MSVC Rust toolchain and Visual Studio C++ Build Tools with the Windows SDK.
- **Linux:** C/C++ build tools and X11, Wayland, and OpenGL development libraries. For Ubuntu, start with:

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libx11-dev libxi-dev libxcursor-dev libxrandr-dev libxinerama-dev libgl1-mesa-dev libwayland-dev libxkbcommon-dev
```

### Run and test

```sh
git clone https://github.com/Heartfilia/LiteText.git
cd LiteText

cargo run --locked

# Open files directly. Quote paths containing spaces.
cargo run --locked -- "/path/to/example.log" "/path/to/config.json"

# Build an optimized executable and run checks
cargo build --locked --release
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings

# Packaging script tests require Python 3
python3 -m unittest discover -s scripts -p 'test_*.py'
```

Ordinary local builds display `dev`. The executable is `target/debug/litetext` or `target/release/litetext` on macOS and Linux. Windows adds `.exe`. **`cargo build` produces the executable only.** Creating a macOS `.app` or DMG or a Windows installer requires the packaging scripts. Windows packaging also requires Inno Setup 6 and the Chinese language file. See the [release guide](docs/RELEASING.md) (in Chinese).

See the [roadmap](docs/ROADMAP.md) for verification status. Windows has additional platform-specific tests. Use the CI results for each target. Tests requiring personal files are excluded from the normal test run.

Run `LITETEXT_TIMINGS=1 cargo run --locked` to print stage timings for reading, decoding, indexing, recovery, search, result preparation, and word wrapping. Output contains stage names and durations only. It omits paths, queries, and document text. These figures measure individual stages; total frame latency also includes other work.

### Releases and project layout

Pushing a `v*` tag triggers the [Release workflow](.github/workflows/release.yml). All targets must pass tests, strict Clippy checks, and builds before the workflow publishes the DMG, EXE, and ZIP packages with a single `SHA256SUMS` file. A push to `main` alone does not publish packages. Rerunning a tag uses its original commit. Builds receive the version through `LITETEXT_VERSION`. See the [release guide](docs/RELEASING.md) (in Chinese).

```text
src/
  main.rs               Application state, windows, menus, and hex view
  editor.rs             Text editor, line numbers, and line operations
  large_editor.rs       Large text indexes, viewport layout, and incremental edits
  text_tools.rs         Find, replace, navigation, and reading aids
  text_processing.rs    Text processing panel and selection edits
  text_processing/      Categories, tool launcher, and offscreen previews
  tool_ui.rs            Tool windows, theme styles, and icons
  line_tools.rs         Line operations and naming conversions
  advanced_search.rs    Cross-tab search, extraction, and result navigation
  multi_edit.rs         Multiple selections and line editing
  clipboard_diff.rs     Read-only comparison with the clipboard
  hex_search.rs         Byte search, text search, and offset navigation
  insert_time.rs        Date and time templates and local formatting
  fonts.rs              System font discovery and workspace font selection
  workspace_theme.rs    Global colors and syntax highlighting
  config.rs             Shared settings and application data directories
  preferences.rs        Preferences and coordination between window saves
  recovery.rs           Session records, encodings, and atomic writes
  scratch.rs            Draft and edit mirrors, scanning, and cleanup
  new_window.rs         Window coordination and session restore
  linkage.rs            File associations and external change detection
  shortcuts.rs          Shortcut definitions, dispatch, and configuration
  json_plugin.rs        JSON formatting and folding
  json_tools.rs         JSON validation, escaping, minification, and field lookup
  web_tools.rs          HTML, headers, cookies, and URLs
  curl_plugin.rs        Offline cURL parsing and code generation
scripts/                Release packaging, file type declarations, and tests
docs/                   Development notes, releases, and verification guides
```

## Feedback and contributions

Report problems or suggest changes in [GitHub Issues](https://github.com/Heartfilia/LiteText/issues). Include your operating system, CPU architecture, LiteText version, steps to reproduce, and expected and actual results. Screenshots help with UI issues. For text processing problems, provide a small, sanitized example. Remove tokens, cookies, private logs, and sensitive recovery data before sharing.

For development, start with the [handoff guide](docs/HANDOFF.md), [roadmap](docs/ROADMAP.md), and [implementation history](docs/PROGRESS.md). These documents are in Chinese. Before submitting changes, run Rust tests, strict Clippy checks, and relevant packaging tests. Verify installation and real upgrades on the target platforms.

## License

LiteText is available under the [MIT License](LICENSE). Dependencies and referenced projects retain their respective licenses.

The bundled Noto Serif, Inter, and JetBrains Mono faces use the [SIL Open Font License 1.1](assets/fonts/reading/OFL.txt). See [font sources and conversion notes](assets/fonts/reading/README.md).
