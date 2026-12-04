<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-on-dark.svg">
    <img src="assets/logo/logo-on-light.svg" height="64" alt="Livecarrier">
  </picture>
</p>

<p align="center"><b>Send-only live streaming. One input in, your destinations out, and nothing else.</b><br>
No switching, no scenes, no overlays, no plugins. A fixed FFmpeg build does the sending, and the window shows what you send next to what actually arrived.</p>

<p align="center">
  <a href="docs/design.ja.md"><b>Design document</b> (Japanese)</a> ·
  <a href="ROADMAP.md">Roadmap (Japanese)</a> ·
  <a href="docs/design/screens/">Screen mock-ups</a> ·
  <a href="docs/ja/README.md">日本語</a>
</p>

> **Status: being built. Nothing that can stream yet.**
> The design document, the look and the logo were approved on 2026-12-04. Version 0.0.1 is only the shell of the app: its window shows the name and the version, and it cannot send anything.

![Design mock-up of the Livecarrier window: one input on the left, a line that branches to four destinations, one of them reconnecting](docs/design/screens/L1-Trouble.png)

<p align="center"><sub>A design mock-up, not a screenshot. The application cannot do this yet, and the video in the picture is a drawing.</sub></p>

## What it will do

Livecarrier takes one input and carries it to the places you stream to. This is the scope of the first version, as written in the [design document](docs/design.ja.md):

- **Input:** a capture device (video and audio), or a built-in test signal (colour bars and a reference tone) for rehearsals and line checks.
- **Output:** a main destination, a backup, and simulcast destinations. Each one can be switched on or off and started or stopped by itself.
- **Protocols:** RTMP, RTMPS and SRT.
- **Reconnecting:** when a destination drops, Livecarrier tries again after 1, 2, 4, 8 and then every 15 seconds, and keeps trying until you stop it.
- **Monitoring:** the picture you are sending, the picture received back from the destination (a "return URL" you set), and both side by side. It flags a return feed that cannot be received, is silent, is frozen or is black.
- **Two PCs:** a backup PC on the same LAN starts sending by itself when the main PC stops.
- **A log** of every start, stop, drop and reconnect, which you can export.
- **A venue file:** all settings for one venue in a single JSON file you can carry around. Stream keys are not stored in it.
- English and Japanese.

## Why

Streaming software tends to break because it does many things. Livecarrier goes the other way: it only sends, so that the person on site can take responsibility for it.

Some will remember Adobe Flash Media Live Encoder, a free encoder whose one job was to send a live stream to a server, and which Adobe no longer supports. Livecarrier is meant to be that kind of tool for today's protocols and hardware. It is not affiliated with Adobe.

## What it will never do

These are rules of the project, not a to-do list.

- **Nothing but sending.** No switching, scenes, compositing, titles or subtitles. No editing of recordings. No plugin system. No comment display, and no control of a platform's dashboard.
- **No leaked stream keys.** Keys are kept in the operating system's key store (Credential Manager on Windows, Keychain on macOS). They are not written in plain text to settings files, logs, the screen, error messages or test output.
- **No guessing.** A state is either confirmed or unknown. Unknown is never shown as "OK". If no return URL is set, the window says "not set".
- **Monitoring never stops the stream.** Monitoring runs apart from sending. If it fails, sending is left alone.
- **No other network traffic.** Livecarrier talks only to the destinations you set, the return URLs you set, and the paired PC on your LAN. No usage data, no update checks.
- **No silent FFmpeg changes.** The bundled FFmpeg is pinned to one version, and is replaced only by a dedicated change that has passed verification.

## Where it stands

Checked against [`ROADMAP.md`](ROADMAP.md) and the issue list on 2026-12-04.

| | |
|---|---|
| Approved | Design document, screen mock-ups, design rules ([`DESIGN.md`](DESIGN.md)), logo |
| Done | Building and pinning the bundled FFmpeg ([#1](https://github.com/kajisho5/Livecarrier/issues/1)). It builds on GitHub Actions for Windows (x86_64) and macOS (arm64), and the record is in [`ffmpeg/PINNED.md`](ffmpeg/PINNED.md). Only the build is checked: sending to a real destination and encoding on a real GPU are not. SRT with a passphrase is not included. |
| Done | Choosing the sending method ([#2](https://github.com/kajisho5/Livecarrier/issues/2)): one process encodes, and a separate process per destination sends. The record is in [`docs/verification/2026-12-send-method.md`](docs/verification/2026-12-send-method.md). |
| Done | The shell of the app and its automatic checks and releases ([#4](https://github.com/kajisho5/Livecarrier/issues/4)). Version 0.0.1 builds and starts on GitHub Actions for Windows and macOS. It cannot send anything. |
| In progress | Choosing encoders ([#3](https://github.com/kajisho5/Livecarrier/issues/3)). Checked on GitHub Actions; not on real GPUs. |
| Not started | Everything else: the core, sending, monitoring, failover |

Planned versions:

| Version | Contents |
|---|---|
| 0.0.1 | The shell of the app only. It cannot send |
| 0.1.0 | Verification, the core, and an app that can send (a prototype) |
| 0.2.0 | Monitoring |
| 0.3.0 | Two-PC failover |
| 1.0.0 | After tests with real capture devices and real destinations are on record |

Not decided yet, and so not promised: screen capture and video-file input, the maximum number of simultaneous destinations, an optional automatic bitrate reduction on a poor line ([#25](https://github.com/kajisho5/Livecarrier/issues/25)), and Windows code signing.

## How it is planned to work

Everything in this section is the plan in the design document. Apart from the FFmpeg build itself, none of it has been built, and the points marked "not verified" have not been tried.

- **Platforms:** Windows and macOS. Tauri 2 with a Rust core and a React window.
- **FFmpeg:** version 8.1.4, built by this project on GitHub Actions rather than taken from someone else's download, without GPL or nonfree components. Its SHA-256 is recorded, and the app refuses to start sending if the file does not match.
- **Encoding:** the PC's hardware H.264 encoder. On Windows it tries NVIDIA, then Intel, then AMD, then the Windows built-in encoder. On macOS it uses VideoToolbox. Audio is AAC. If no encoder works, it says why and does not start.
- **One capture, many senders:** the capture device is opened and encoded once, and each destination gets its own sender, so that one stuck destination does not spread to the others.
- **Accident prevention:** stop is a one-second long press, a "live lock" freezes settings while on air, the PC is kept awake, and a pre-flight check must pass before sending starts.
- **Failover without double sending:** if a return URL is set, the backup PC takes over only when both the main PC's heartbeat and the return feed are gone. It never hands back automatically.

Not verified yet:

- Which of the two candidate sending methods to use. This is decided by breaking connections on purpose in [#2](https://github.com/kajisho5/Livecarrier/issues/2), and nothing after it is built until then.
- How stable the Windows built-in encoder is, and whether the SRT library can be part of an LGPL build.
- Whether the viewer-facing streams of the large public platforms can be used as a return feed. The first version targets destinations where you can set the URL yourself, such as your own server or a CDN.
- How quickly a destination accepts a second sender on the same key during failover. This differs by destination.
- Anything on real capture hardware.

## The family

Three small tools for the streaming PC. Each one works alone.

| | | |
|---|---|---|
| [Livecanary](https://github.com/kajisho5/Livecanary) | Watches the streaming PC and warns early | Available as pre-release builds for Windows and macOS. The newest is [0.4.0](https://github.com/kajisho5/Livecanary/releases/tag/v0.4.0) (2026-12-04). |
| **Livecarrier** | Sends the stream | Being built. Version 0.0.1 is the shell only |
| [Livenest](https://github.com/kajisho5/Livenest) | Prepares the PC | Design approved, not built |

If Livecanary is installed on the same PC, Livecarrier is planned to show its result as one line in the pre-flight check. It will only read a file that Livecanary writes.

## Licence

Livecarrier's own code is released under the [MIT Licence](LICENSE).

The bundled FFmpeg is planned to be used under the LGPL (version 2.1 or later), with its source, build settings and licence text shipped next to the app.

---

Made by SEVENTHWELL. Livecarrier is not affiliated with Adobe, the FFmpeg project, or any streaming service.
