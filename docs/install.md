# Install Simpul

Simpul is a native desktop swimlane flowchart editor.
The builds do not have an Apple or Microsoft signature.
Thus, macOS and Windows show a warning the first time that you open the app.
This is expected.
Do the steps below one time for each new version.

## Download

1. Open the [Releases page](https://github.com/frsswq/simpul/releases) of the `frsswq/simpul` repository.
   The repository is private.
   If you get a "404" page, ask the repository owner for access.
2. Open the latest release.
3. Download the file for your computer:

| Computer | File |
| --- | --- |
| Mac (Apple chip or Intel) | `Simpul-<version>-macos-universal.dmg` |
| Windows | `Simpul-<version>-windows-x64-setup.exe` |
| Linux | `Simpul-<version>-linux-x64.tar.gz` |

## macOS

1. Open the `.dmg` file.
2. Drag `Simpul` into the `Applications` folder.
3. Open `Simpul` from the `Applications` folder.
   macOS shows the message "Apple could not verify Simpul is free of malware".
   Click **Done**.
   Do not click **Move to Trash**.
4. Open **System Settings** > **Privacy & Security**.
5. Scroll down to the **Security** section.
   Find the line "Simpul was blocked to protect your Mac".
   Click **Open Anyway**.
6. Confirm with your password or Touch ID, then click **Open Anyway** again.

After these steps, Simpul opens normally.

On macOS 14 (Sonoma) or earlier, you can also Control-click `Simpul` in `Applications` and select **Open**.

### Alternative: Terminal

If you use Terminal, you can do steps 3 to 6 with one command after step 2:

```bash
xattr -dr com.apple.quarantine /Applications/Simpul.app
```

### Update to a new version

Download the new `.dmg` and replace `Simpul` in `Applications`.
macOS shows the warning again for the new version.
Do steps 3 to 6 again.

## Windows

1. Double-click the downloaded `Simpul-<version>-windows-x64-setup.exe` file.
2. If Windows shows "Windows protected your PC", click **More info**, then click **Run anyway**.
3. Follow the Setup wizard to install Simpul.
   The installer installs Simpul to your user folder (`%LOCALAPPDATA%\Programs\Simpul`), adds a Start Menu shortcut, adds an optional Desktop shortcut, and registers Simpul in **Open with** for `.vsdx` and `.drawio` files.
   It does not need administrator rights.
4. Keep **Launch Simpul** selected on the final screen and click **Finish**, or open **Simpul** from the Start Menu.

### Set Simpul as the default app for `.vsdx` or `.drawio`

1. Right-click a `.vsdx` or `.drawio` file in File Explorer.
2. Select **Open with** > **Choose another app**.
3. Select **Simpul** and click **Always**.

You can also change defaults later in Windows **Settings** > **Apps** > **Default apps** > **Simpul**.

### Update or uninstall

- To update, run the newer `Simpul-<version>-windows-x64-setup.exe` installer.
  It upgrades your existing installation in place.
- To uninstall, open Windows **Settings** > **Apps** > **Installed apps**, find **Simpul**, and click **Uninstall**.
- A standalone portable `simpul-<version>.exe` binary is also available on the Releases page if you prefer not to run the installer.

## Linux

```bash
tar -xzf Simpul-<version>-linux-x64.tar.gz
cd Simpul-<version>-linux-x64
./install.sh
```

The script installs Simpul to `~/.local/bin/simpul` and adds an application menu entry.

## Your work is safe during updates

Simpul keeps a local autosave copy of your open workbook.
An update does not delete it.

- macOS: `~/Library/Application Support/simpul/drafts`
- Windows: `%LOCALAPPDATA%\simpul\drafts`
- Linux: `~/.local/share/simpul/drafts`
