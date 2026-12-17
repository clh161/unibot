🌙 **Rolling nightly build** of `main` at [`__SHORT_SHA__`](https://github.com/__REPO__/commit/__SHA__), built __DATE__. This release is replaced on every merge.

| File | What |
|---|---|
| `Unibot-nightly-arm64.dmg` | Disk image: open it and drag **Unibot** to **Applications**. |
| `Unibot-nightly-arm64.app.zip` | The same app, zipped. |

Apple Silicon Macs only.

### ⚠️ First launch: the app is not notarized

There is no Apple Developer ID yet, so macOS blocks the first launch.

1. Open **Unibot** from Applications. macOS says it cannot verify the app. Press **Done** (not Move to Trash).
2. Open **System Settings > Privacy & Security**, scroll down, and press **Open Anyway** next to the Unibot message. Confirm with your password.
3. On macOS 14 and older you can instead Control-click (right-click) Unibot in Applications, choose **Open**, then **Open** again.

If macOS still refuses, run `xattr -dr com.apple.quarantine /Applications/Unibot.app` in Terminal once.

### 🔐 Permissions after an update

Each build is signed ad hoc, so macOS may treat an updated Unibot as a new app. If the panel asks for **Screen Recording** or **Accessibility** again after an update, open that System Settings page, select **Unibot**, remove it with **−**, then press the panel's button to add it again and switch it on.

Your profiles, rules and snapshots in `~/Library/Application Support/Unibot` are kept across updates.
