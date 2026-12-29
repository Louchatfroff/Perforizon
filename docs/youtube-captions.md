# YouTube captions in the game

This option shows, in the game, the captions that YouTube already displays in your web browser. It is off by default. It operates on Windows only.

**Warning:** the YouTube terms of service may not allow this. The terms put limits on software that reads the content of the site. Read the terms before you use this option. You use it at your own risk.

**Test status:** the unit tests operate. Nobody has tried the full chain with a real YouTube page, a real browser and the game.

## How it operates

1. The browser extension reads the caption text on a YouTube watch page. It reads only the text that the page displays.
2. The browser gives the text to a small program, the relay (`perforizon-captions.exe`).
3. The relay gives the text to the game through a named pipe. Only your Windows user can open this pipe.
4. The game shows the text on the lyrics line of the media display. A caption replaces the lyrics. It goes away 3 seconds after the last message.

The extension does not download captions, does not read cookies and sends nothing on the network. The extension, the relay and the game do not write captions to a file or a log.

## Install

You need the `captions` folder of the Perforizon package. It contains `perforizon-captions.exe`, `captions-host.ps1` and the `extension` folder.

1. Copy the `captions` folder to a location that you will keep, for example your Documents folder. If you move it later, do steps 2 to 4 again.
2. Open PowerShell in this folder and run:

   ```powershell
   powershell -ExecutionPolicy Bypass -File .\captions-host.ps1 register
   ```

   The script writes two small JSON files in the folder. It also writes one registry key for each browser (Chrome, Edge and Firefox) in `HKEY_CURRENT_USER`. It does not need administrator rights.
3. Install the extension:
   - **Chrome** (`chrome://extensions`) or **Edge** (`edge://extensions`): set Developer mode to on. Select **Load unpacked**. Select the `extension` folder.
   - **Firefox** (`about:debugging#/runtime/this-firefox`): select **Load Temporary Add-on**. Select `extension/manifest.json`. Firefox removes this add-on when it closes, because the add-on has no signature. If captions do not show, let the add-on access `www.youtube.com` on its permissions page.
4. Start the game. Open the media settings. Set **YouTube captions** to on.
5. Open a YouTube video and set its captions to on. If you came from a different YouTube page, load the watch page again (F5): the extension starts only on watch pages.

## If captions do not show

- Make sure that the browser displays the captions. The game cannot show captions that the page does not display.
- Keep the YouTube window visible. A browser can slow or stop a page that is behind a full-screen game.
- Do not run the game as administrator. The relay cannot send text to it.
- If two games run at the same time, only the first game receives captions.
- After you install the relay, wait 10 seconds or load the page again.

## Remove

1. In the `captions` folder, run:

   ```powershell
   powershell -ExecutionPolicy Bypass -File .\captions-host.ps1 unregister
   ```

2. Remove the extension on the extensions page of the browser.
3. Delete the `captions` folder.

## Build from source

`cargo build --release -p horizon-media --bin perforizon-captions` builds the relay. Put it in one folder with `crates/horizon-media/captions-host.ps1` and `crates/horizon-media/extension`. `tools/package_windows.ps1` makes this folder for a release.

The `key` in `extension/manifest.json` is a public key. It gives the unpacked extension a fixed identifier, and the relay registration accepts only this identifier. The private key was not kept.
