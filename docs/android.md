# Android Companion App

Caviar for Android shows your inbox, finances, packages, event tickets and jobs, lets you answer workflow prompts, and tells you when a workflow needs you. It talks only to your own server and has no Google services, analytics or ads. It needs Android 9 or later.

- [Install](#install)
- [Pair with your server](#pair-with-your-server)
- [Notifications](#notifications)
- [Offline use and tickets](#offline-use-and-tickets)
- [Foldables](#foldables)
- [Development](#development)

## Install

Signed APKs are attached to the `android-v*` entries on the [Releases page](https://github.com/Davidblkx/caviar/releases). The app has its own version numbers, separate from the server's. It needs Caviar **v1.12** or later.

**With automatic updates**: install [Obtainium](https://github.com/ImranR98/Obtainium), add the app `https://github.com/Davidblkx/caviar`, and filter the releases by title with the regular expression `^Android v`, because server releases are in the same repository and have no APK.

**By hand**: download `caviar-android-vX.Y.Z.apk`, open it, and allow your browser or file manager to install apps. To check the download first, compare it with the `.sha256` file next to it:

```bash
sha256sum --check caviar-android-vX.Y.Z.apk.sha256
```

## Pair with your server

1. In Caviar's web page, open **Settings → API Tokens** and create a token with the **Full** scope. Tokens with other scopes work, but the app is then read-only: it cannot answer prompts, change anything or register for push notifications.
2. The web page shows a QR code once, right after creating the token. Check the **Server URL** above it: it must be an address the *phone* can reach, not `localhost`.
3. In the app, tap **Scan QR code**. You can also enter the server URL and token by hand.

The token is stored encrypted with a key that never leaves the phone, and is not part of backups. If you lose the phone, revoke the token in **Settings → API Tokens**; this also ends its push notifications.

### Tailscale, LAN and certificates

- **Tailscale or LAN**: use the address your phone sees, such as `http://100.x.y.z:8080` or `http://192.168.1.10:8080`. The app shows its saved data whenever the server cannot be reached.
- **Plain HTTP** is allowed because VPN and LAN servers often have no certificate, but anyone on the way can then read the token. Use it only inside a VPN or a network you trust.
- **Self-signed certificates**: install your certificate authority on the phone (Android's *Settings → Security → Encryption & credentials → Install a certificate → CA certificate*). The app trusts the authorities you install. It never skips the check.

## Notifications

Workflows send notifications with the [`notify`](nodes/notify.md) node; nothing else does. They reach the phone in one of two ways.

### Instantly, with UnifiedPush

[UnifiedPush](https://unifiedpush.org/) delivers messages through a push app of your choice, also while Caviar is closed.

1. Install a push app (a *distributor*): [Sunup](https://f-droid.org/packages/org.unifiedpush.distributor.sunup/) needs no setup, and [ntfy](https://f-droid.org/packages/io.heckel.ntfy/) can also use your own ntfy server.
2. Open Caviar. If there is one push app, it is used automatically. With several, choose one in **Settings → Notifications**.
3. The same card says **Delivered instantly through …** once your server has accepted the registration.

Exclude the push app from battery optimization if notifications arrive late.

**What the push server sees**: only that a message was sent to your phone, and when. The message itself says no more than "there is something new" and is encrypted. The app then fetches the title and text directly from your server.

### Every 15 minutes, without a push app

Without a push app, or while it does not work, Caviar checks for new notifications in the background about every 15 minutes. Android may delay this to save battery. No setup is needed.

### Example: approve something from the phone

Put `notify` right before `await_validation`. Tapping the notification opens the prompt:

```json
{
  "name": "Approve from the phone",
  "status": "inactive",
  "definition": {
    "entry_node_id": "tell",
    "nodes": {
      "tell": {
        "id": "tell",
        "label": "Tell me",
        "node_key": "notify",
        "input": {
          "title": "Approval needed",
          "body": "A workflow is waiting for your decision.",
          "severity": "action",
          "link_type": "job"
        },
        "branches": { "ok": "ask" }
      },
      "ask": {
        "id": "ask",
        "label": "Ask me",
        "node_key": "await_validation",
        "input": { "title": "Go ahead?", "message": "Approve to continue." },
        "branches": {}
      }
    }
  }
}
```

## Offline use and tickets

Everything you see is also saved on the phone, so all five tabs work without a connection. Changes need one: their buttons are disabled until you are back online.

Tickets are made for places with no signal:

- **QR tickets** are drawn by the phone. **Full screen, bright** raises the brightness for the scanner and restores it when closed.
- **Files** (PDF or image) of upcoming events are downloaded in advance, up to 20 MB each. A check mark in the event list means that every ticket file of the event is on the phone. Tap larger files once while online to save them.
- **Link tickets** open a website and do need a connection.

Open the app once while online after adding tickets. **Settings → Offline data** shows what is saved. **Disconnect** deletes all of it.

## Foldables

On the cover screen the app has a bottom bar and shows one thing at a time. Unfolded (Galaxy Z Fold and similar, also tablets), it has a rail on the side, with the list on the left of the fold and the details on the right. Unfolding keeps what you had open, including a half-filled form. QR codes are never drawn across the fold.

## Development

The app is in [`android/`](../android): Kotlin, Jetpack Compose and Material 3, with open-source dependencies only.

You need JDK 21 and the Android SDK, with `ANDROID_HOME` set to its folder. Gradle downloads everything else.

```bash
cd android
./gradlew testDebugUnitTest lintDebug assembleDebug
```

The APK is written to `app/build/outputs/apk/debug/`. To use it with a server on your computer, forward the port and pair with `http://127.0.0.1:8080`:

```bash
adb install app/build/outputs/apk/debug/app-debug.apk
adb reverse tcp:8080 tcp:8080
```

Releases are described in [Creating a Release](create-release.md#3-releasing-the-android-companion-app-android-v).
