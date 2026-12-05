# Livecarrier manual

Livecarrier takes one input and sends it to your destinations. That is all it does. This manual uses the words you see on screen. The detailed rules are in the [design document](design.ja.md) (Japanese).

> **This is a preview.** It has not yet been tried with real capture devices or real streaming services ([#19](https://github.com/kajisho5/Livecarrier/issues/19), [#37](https://github.com/kajisho5/Livecarrier/issues/37)). Rehearse with the same equipment and destinations before a real show.

## Install

- **Windows:** download `Livecarrier_<version>_x64-setup.exe` from the releases page and open it. It is not signed yet, so Windows shows "Windows protected your PC". Press "More info", then "Run anyway".
- **macOS (Apple silicon):** download `Livecarrier_<version>_aarch64.dmg` from the releases page, open it, and move Livecarrier to Applications. It is notarized by Apple.
- When you send from a capture device, macOS asks to let Livecarrier use the camera and microphone. Without that, it cannot read the picture and sound. You can change this later in System Settings, Privacy & Security.

Livecarrier sends no usage data and does not check for updates. It talks only to the destinations you set, the return addresses, and the other PC of a pair (on your LAN).

## Set up a venue file

One venue file holds the settings for one venue: input, picture and sound quality, destinations, monitoring, and pairing. Stream keys are not written in the venue file. They are kept in this PC's key store (Credential Manager on Windows, Keychain on macOS).

1. The first time, you see "Open a venue file". Press "Make a new one", or "Open a venue file" to open one you made before.
2. While not sending, press the key button in the top bar ("Edit the venue"). Changes are saved to the venue file at once. A value that cannot be used shows the reason under its field.

### Input

- Choose "Capture device" or "Test signal" (color bars and a tone). Use the test signal for rehearsals and to check the line.
- Choose the picture size and frame rate, the video bitrate (kbps), the keyframe interval, and the audio bitrate. Every destination gets the same stream.
- If the camera is mounted on its side, choose "Turn 90° clockwise (vertical)" or "Turn 90° counterclockwise (vertical)" to send a vertical picture.

### Destinations

- Press "Add a destination". Enter a name, a slot (Main, Backup, or Extra), the protocol (SRT, RTMPS, or RTMP), the address, and the key.
- A key you enter is saved in the key store and never shown again. Entering it again replaces it.
- **Check each service's rules on simulcasting yourself.** Livecarrier does not check them.
- In "Return address", enter a URL where you can pull back what the destination received (your own server or CDN, for example). Without one, the return shows "Not set". Whether the public viewer feed of large streaming services can be pulled back has not been checked.

### Monitoring

Set how long before silence, a frozen picture, or a black picture raises an alarm, the loudness target, the alarm sound, and which destination's return to watch. These change only what is watched. What is sent stays the same.

## Send

1. While not sending, the pre-start checks appear under the return picture (capture device, keys, encoder, bundled FFmpeg). If one fails, it shows why and you cannot start. If Livecanary is installed on the same PC, its result also shows in one line.
2. "Start all" starts every destination that is switched on. You can also start each destination with the start button on its row.
3. Settings are locked while sending. The PC does not sleep.
4. To stop, **hold** the stop button of each destination **for 1 second**. A short press does not stop it.

When a destination drops, Livecarrier reconnects after 1, 2, 4, and 8 seconds, then every 15 seconds, until you stop it. A destination whose line cannot keep up shows "Line congested since …". If the encoder keeps failing, Livecarrier switches to the fallback encoder that passed its test before the start.

## Watch

- The picture being sent is at the top left, and the return picture is under it.
- An alarm goes off when the return cannot be received, freezes, goes black or silent, or loses one channel. An alarm stays until you press "I have seen this".
- The button with three lines in the top bar ("Show the record") opens the show record. Start, stop, drop, and reconnect times are kept. "Save as CSV" exports it. How many days the record is kept can be changed on the record screen.

## Pair (two PCs)

If the main PC stops, the backup PC on the same LAN starts sending by itself.

1. On both PCs, open "Pair" while editing the venue, choose "Use", and enter "Other PC (address:port)", "Listen on port", and "Passphrase" (12 characters or more, no spaces, the same on both). Set "This PC" to "Main" on one and "Standby backup" on the other.
2. Start sending on the main PC. Press "Stand by" on the backup PC. The top bar shows the other PC. When it cannot be seen, it shows a line such as "The main PC is out of sight."
3. The backup takes over when the main PC's notices stop for the set number of seconds, or when none of the main PC's destinations get through for the set time. With a return address, it also checks that the return has stopped before taking over. It does not take over when a person stopped the main PC.
4. After taking over, it does not hand back by itself. When the main PC is back, hold "Hold to hand back" on the backup PC for 1 second.

"When the return cannot tell" chooses what to do without a return address. With "Take over", both PCs may send to the same key if only the LAN between them breaks. Breaking the LAN between two real PCs has not been tried yet ([procedure](verification/2026-12-pair.md), Japanese).

## When something is wrong

| What you see | What to do |
|---|---|
| The pre-start check cannot find the capture device | Reconnect the device and choose it again while editing. On macOS, check the camera and microphone permission |
| A key is missing | Enter the key for that destination while editing |
| FFmpeg is missing or does not match | Reinstall Livecarrier |
| A destination keeps reconnecting | Check the address and key, and that the event has started on the service |
| The return cannot be received | Check the return address, and that the service can play it |

## Licenses

Livecarrier's own code is under the MIT License. The bundled FFmpeg is built under LGPL 2.1 or later. The license texts of the components shipped with the app can be read under "Licenses" in the app (on the "Open a venue file" screen, and at the bottom left while editing the venue). The FFmpeg and libsrt sources and the FFmpeg build settings are published with each release.

Made by SEVENTHWELL. Livecarrier is not affiliated with Adobe, the FFmpeg project, or any streaming service.
