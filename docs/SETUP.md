# One-time setup

These steps need you. Nothing here can be done for you, because each one
involves a secret or your tablet.

## 1. Create the signing key (once, ever)

Android only installs an update if it is signed with the same key as the
installed app. Losing this key means uninstalling the app and losing its data.

On any computer with Java installed:

```bash
keytool -genkeypair -v -keystore surgery-release.jks -alias surgery \
  -keyalg RSA -keysize 4096 -validity 36500
```

Pick a strong password and keep it with the key.

**Back it up** in your private Google Drive folder: the `.jks` file and its
password. Do not share the folder. Never commit the key to the repo
(`.gitignore` blocks `*.jks` and `*.keystore`).

## 2. Give the key to GitHub Actions

In the repo on GitHub: Settings > Secrets and variables > Actions > New
repository secret. Add three secrets:

| Name                         | Value                                     |
|------------------------------|-------------------------------------------|
| `ANDROID_KEYSTORE_B64`       | output of `base64 -w0 surgery-release.jks` |
| `ANDROID_KEYSTORE_PASSWORD`  | the key password                          |
| `ANDROID_KEY_ALIAS`          | `surgery`                                 |

Without these, the build still runs but the APK is unsigned and will not
install.

## 3. Optional: automatic sync fixes

Add the secret `ANTHROPIC_API_KEY` to let a failed upstream sync start a
Claude Code fix on its own branch, with a pull request for your review.
Each attempt uses API credits. Without the key, a failed sync only opens an
issue.

## 4. Install on the Pad 3 with Obtainium

1. Install Obtainium (from its GitHub releases or F-Droid).
2. Add app > paste the repo URL
   `https://github.com/therealycan-png/Surgery-for-files`.
3. New builds appear as **draft** releases. Publish one on GitHub when you
   want it; Obtainium then offers the update.

## 5. Optional: the page helper (Word and PowerPoint pages)

Editing Word and PowerPoint text works without it. The helper adds the real
pages (tap a line to edit it), "Save as PDF" and "Open as PDF".

1. Install Termux from F-Droid or from its GitHub releases (not the Play
   Store).
2. Open Termux and run (about 1 GB, a few minutes):

   ```
   curl -fsSL https://raw.githubusercontent.com/therealycan-png/Surgery-for-files/HEAD/surgery/termux-helper/install.sh | bash
   ```

3. In Surgery for Files, tap **Start helper** and allow "run commands in
   Termux" when Android asks. Tap Start helper again after allowing.

Your own fonts: put .ttf or .otf files in **Documents/Surgery Fonts** (run
`termux-setup-storage` in Termux once so it can see that folder).

The helper only listens on the tablet itself (127.0.0.1), needs the app's
secret token for every request, and stops after 10 idle minutes.
