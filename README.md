<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-on-dark.svg">
    <img src="assets/logo/logo-on-light.svg" height="64" alt="Livecarrier">
  </picture>
</p>

<p align="center"><b>Send-only live streaming. One input in, your destinations out, and nothing else.</b><br>
No switching, no scenes, no overlays, no plugins. A fixed FFmpeg build does the sending, and the window shows what you send next to what actually arrived.</p>

<p align="center">
  <a href="docs/manual.md"><b>Manual</b></a> ·
  <a href="docs/design.ja.md">Design document (Japanese)</a> ·
  <a href="ROADMAP.md">Roadmap (Japanese)</a> ·
  <a href="docs/ja/README.md">日本語</a>
</p>

> **Status: a preview. Not yet tried with real capture devices or real streaming services.**
> Sending, monitoring and two-PC failover are built, and each has been checked automatically on GitHub Actions virtual machines (Windows and macOS) with a test signal sent to receivers on the same machine. Real capture hardware ([#19](https://github.com/kajisho5/Livecarrier/issues/19)), real destinations ([#37](https://github.com/kajisho5/Livecarrier/issues/37)) and pulling the LAN cable between two real PCs ([#18](https://github.com/kajisho5/Livecarrier/issues/18)) have not been tried. Rehearse before you rely on it.

![The Livecarrier window while sending: one input on the left, a line that branches to four destinations, one of them reconnecting](docs/verification/2026-12-screens/L1-en.png)

<p align="center"><sub>The app's own screen code, drawn in a browser with made-up data (Delta Capture 4K, Example Live). Not a capture of a real stream.</sub></p>

## What it does

Livecarrier takes one input and carries it to the places you stream to.

- **Input:** a capture device (video and audio), or a built-in test signal (colour bars and a reference tone) for rehearsals and line checks. The picture can be turned 90° for vertical streams.
- **Output:** a main destination, a backup, and extra destinations. Each one can be switched on or off and started or stopped by itself.
- **Protocols:** RTMP, RTMPS and SRT.
- **Reconnecting:** when a destination drops, Livecarrier tries again after 1, 2, 4, 8 and then every 15 seconds, and keeps trying until you stop it. A destination whose line cannot keep up is marked as congested.
- **Monitoring:** the picture and sound you are sending, and the picture received back from the destination (a "return address" you set), side by side. It raises an alarm when the return cannot be received, is frozen, black, silent, or silent on one side.
- **Two PCs:** a backup PC on the same LAN starts sending by itself when the main PC stops. It never hands back by itself.
- **Accident prevention:** stop is a one-second hold, settings are locked while sending, the PC is kept awake, and pre-start checks (device, keys, encoder, bundled FFmpeg, and a real-time trial encode) must pass first.
- **A record** of every start, stop, drop and reconnect, which you can save as CSV.
- **A venue file:** all settings for one venue in a single file you can carry around. Stream keys are not stored in it.
- English and Japanese.

How to use it is in the [manual](docs/manual.md).

## Why

Streaming software tends to break because it does many things. Livecarrier goes the other way: it only sends, so that the person on site can take responsibility for it.

Some will remember Adobe Flash Media Live Encoder, a free encoder whose one job was to send a live stream to a server, and which Adobe no longer supports. Livecarrier is meant to be that kind of tool for today's protocols and hardware. It is not affiliated with Adobe.

## What it will never do

These are rules of the project, not a to-do list.

- **Nothing but sending.** No switching, scenes, compositing, titles or subtitles. No editing of recordings. No plugin system. No comment display, and no control of a platform's dashboard.
- **No leaked stream keys.** Keys are kept in the operating system's key store (Credential Manager on Windows, Keychain on macOS). They are not written in plain text to settings files, logs, the screen, error messages or test output.
- **No guessing.** A state is either confirmed or unknown. Unknown is never shown as "OK". If no return address is set, the window says "Not set".
- **Monitoring never stops the stream.** Monitoring runs apart from sending. If it fails, sending is left alone.
- **No other network traffic.** Livecarrier talks only to the destinations you set, the return addresses you set, and the paired PC on your LAN. No usage data, no update checks.
- **No silent FFmpeg changes.** The bundled FFmpeg is pinned to one version, and is replaced only by a dedicated change that has passed verification.

## Where it stands

Checked against [`ROADMAP.md`](ROADMAP.md) and the issue list on 2026-12-05.

| | |
|---|---|
| Built and checked automatically | The core, sending, monitoring and two-PC failover (milestones M1 to M4 in the roadmap). Each check is recorded in [`docs/verification/`](docs/verification/). They ran on GitHub Actions virtual machines, without a GPU on Windows |
| Checked every release | Five hours of continuous sending on Windows and macOS before each release ([#38](https://github.com/kajisho5/Livecarrier/issues/38)). The result goes into the release notes |
| Partly done | Choosing encoders ([#3](https://github.com/kajisho5/Livecarrier/issues/3)): what FFmpeg prints when no encoder works is recorded only for the GPU encoders. Getting ready to ship ([#20](https://github.com/kajisho5/Livecarrier/issues/20)): the manual, the licence texts in the app, and FFmpeg's sources in each release are done; Windows code signing is not decided |
| Needs people and hardware | Real capture devices ([#19](https://github.com/kajisho5/Livecarrier/issues/19)), a table of real destinations by protocol ([#37](https://github.com/kajisho5/Livecarrier/issues/37)), pulling the LAN between two real PCs ([#18](https://github.com/kajisho5/Livecarrier/issues/18)), and the macOS camera and microphone permission prompt ([#58](https://github.com/kajisho5/Livecarrier/issues/58)) |

Versions:

| Version | Contents |
|---|---|
| 0.0.1 | The shell of the app only. It cannot send |
| 0.3.0 | Sending, monitoring and two-PC failover, as a preview. 0.1.0 and 0.2.0 were skipped because everything was ready together |
| 1.0.0 | After tests with real capture devices and real destinations are on record. Not raised automatically |

Not decided yet, and so not promised: screen capture and video-file input, the maximum number of simultaneous destinations, an optional automatic bitrate reduction on a poor line ([#25](https://github.com/kajisho5/Livecarrier/issues/25)), and Windows code signing.

## How it works

- **Platforms:** Windows (x86_64) and macOS (Apple silicon). Tauri 2 with a Rust core and a React window.
- **Two processes:** the window and a separate sender. If the window crashes or is closed, the sender keeps sending, and the window connects to it again when it is opened.
- **FFmpeg:** version 8.1.4, built by this project on GitHub Actions rather than taken from someone else's download, without GPL or nonfree components. Its SHA-256 is recorded in [`ffmpeg/PINNED.md`](ffmpeg/PINNED.md), and sending does not start if the file does not match.
- **Encoding:** the PC's H.264 encoder. On Windows it tries NVIDIA, then Intel, then AMD, then the Windows built-in encoder. On macOS it uses VideoToolbox. Audio is AAC. If the encoder keeps failing while sending, it switches once to a fallback encoder that passed its own trial before the start.
- **One capture, many senders:** the capture device is opened and encoded once, and each destination gets its own sender, so that one stuck destination does not spread to the others.
- **Failover without double sending:** if a return address is set, the backup PC takes over only when the return feed has stopped too. Without one, you choose whether the backup takes over or waits for a person. The two PCs sign their messages with a shared passphrase.

Not verified yet:

- Anything on real capture hardware or a real GPU.
- Whether the viewer-facing streams of the large public platforms can be used as a return feed. The return address is meant for destinations where you can set the URL yourself, such as your own server or a CDN.
- How quickly a destination accepts a second sender on the same key during failover. This differs by destination.

## The family

Three small tools for the streaming PC. Each one works alone.

| | | |
|---|---|---|
| [Livecanary](https://github.com/kajisho5/Livecanary) | Watches the streaming PC and warns early | Pre-release builds for Windows and macOS |
| **Livecarrier** | Sends the stream | A preview |
| [Livenest](https://github.com/kajisho5/Livenest) | Prepares the PC | Design approved |

If Livecanary is installed on the same PC, Livecarrier shows its result as one line in the pre-start checks. It only reads a file that Livecanary writes.

## Licence

Livecarrier's own code is released under the [MIT Licence](LICENSE).

The bundled FFmpeg is built under the LGPL (version 2.1 or later). The licence texts of everything shipped with the app can be read under "Licenses" in the app. FFmpeg's source and build settings, and the source of the libsrt library built into it, are published with each release.

---

Made by SEVENTHWELL. Livecarrier is not affiliated with Adobe, the FFmpeg project, or any streaming service.
