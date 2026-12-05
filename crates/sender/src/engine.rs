//! 送出役の中身：窓の頼みを受け、FFmpeg を動かし、状態を答える（#8、#43）。
//!
//! 判断（状態の移り変わり、つなぎ直し、行の組み立て）はすべて中核（`livecarrier-core`）を呼ぶ。
//! ここは、中核が「起動して」「止めて」と言ったとおりに処理を動かし、出来事を中核へ渡すだけ。

use crate::child::{self, Proc};
use crate::hash::check_pinned;
use crate::keys::KeySource;
use crate::pair_link::Link;
use crate::record::FfmpegLog;
use livecarrier_core::args::{capture_with_monitor, forward, Os, VideoEncoder};
use livecarrier_core::check::Picked;
use livecarrier_core::congestion::{is_overrun, Congestion};
use livecarrier_core::fallback::{Verdict, Watch};
use livecarrier_core::ipc::{
    Awake, CaptureView, DestinationView, OutView, PairStatus, Refusal, Request, Response, Session,
    Status, PROTOCOL,
};
use livecarrier_core::log::ffmpeg_log_line;
use livecarrier_core::pair::{self as pairing, Heard, OutNotice, OutState, ReturnSeen};
use livecarrier_core::pinned;
use livecarrier_core::plan::enabled_outputs;
use livecarrier_core::profile::{self, Output, Profile, Role};
use livecarrier_core::progress::{classify_exit, encoder_failed, Block};
use livecarrier_core::redact::{redact, CommandLine, StreamKey};
use livecarrier_core::state::{Action, Capture, Destination, State};
use livecarrier_core::VERSION;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 取り込み・圧縮の処理の進み具合がこれより古ければ、実測を「分からない」にする（#14）。FFmpeg は 0.5 秒ごとに書く。
const CAPTURE_SEEN_FRESH: Duration = Duration::from_secs(3);

/// 窓から受け取った戻りの映像の様子がこれより古ければ「分からない」にする（#18）。窓は 0.25 秒ごとに送る。
const RETURN_SEEN_FRESH: Duration = Duration::from_secs(3);

/// 引き継いで始められなかったとき、始め直すまでの間（#18）。
const TAKEOVER_RETRY: Duration = Duration::from_secs(2);

/// 人が止めたときに、メインが相手へ送る「止めた」の知らせの数（#18）。1つが落ちても届くように。
const FAREWELL_NOTICES: usize = 3;

/// 送出役のなかの出来事。
pub enum Event {
    /// 窓からの頼み。答えは `reply` へ送る。
    Request {
        request: Request,
        reply: Sender<Response>,
    },
    /// 送り出しの処理の進み具合。
    Progress { unit: usize, gen: u64, block: Block },
    /// 送り出しの処理で、受け渡しを読む UDP の部品があふれて、届いた分を捨てた（#45）。
    Overrun { unit: usize, gen: u64 },
    /// 取り込み・圧縮の処理の進み具合（#14。送っている映像の実測として出す）。
    CaptureProgress { gen: u64, block: Block },
    /// 窓がつないだ。
    ClientConnected,
    /// 窓のつながりが切れた。
    ClientGone,
    /// 答えを窓へ書き終えた（書けなかったときも送る）。終わる前に、答えを書き終えるのを待つため。
    Answered,
}

/// 1つの処理（取り込み・圧縮、または配信先1つの送り出し）。
struct Unit<S> {
    state: S,
    proc: Option<Proc>,
    /// 何回目に起動した処理か。前の処理の進み具合を取り違えないため。
    gen: u64,
}

/// 現場ファイルで「使う」になっている配信先1つ。始めていなくても持つ（画面に「始めていない」と出すため）。
struct DestUnit {
    id: String,
    label: String,
    output: Output,
    /// 受け渡しの口。取り込み・圧縮の行は、始めていない配信先の口にも送る。
    port: u16,
    /// 送り出しの行。配信先を始めるたびに、そのときのキーで作り直す。
    line: Option<CommandLine>,
    unit: Unit<Destination>,
    /// 回線の詰まり（#45）。送り出しの処理を起動するたびに測り直す。
    congestion: Congestion,
}

struct Running {
    session: Session,
    /// 始めた時刻。
    began: Duration,
    capture_line: CommandLine,
    /// 現場ファイル（予備の方式に切り替えたときに、取り込み・圧縮の行を作り直すため）。
    profile: Profile,
    os: Os,
    /// 圧縮の部品の失敗を数え、予備の方式に切り替えるかを決める（#44）。
    watch: Watch,
    /// 伏せ字に使うキー（このあいだに読んだもの）。
    keys: Vec<StreamKey>,
    capture: Unit<Capture>,
    /// 送っている映像の監視の口（#14）。取り込み・圧縮の処理が書き、窓の監視の処理が読む。
    monitor_port: u16,
    /// 取り込み・圧縮の処理の最後の進み具合と、受け取った時刻（#14）。処理を起動するたびに消す。
    capture_seen: Option<(Duration, Block)>,
    dests: Vec<DestUnit>,
    /// 利用者が止めた。処理が全部終わったら片付ける。
    stopping: bool,
    /// スリープを防ぐ頼み（#12）。`Running` を片付けると取り下げる。頼めなかったら `None`。
    awake: Option<crate::awake::Awake>,
}

/// 二重化（#18、設計書 7.6）。現場ファイルに `pair` があり、送出の最中か待機のあいだだけ持つ。
struct PairState {
    link: Link,
    /// 現場ファイルの `pair`（メインへ戻したときに見張りを作り直すため）。
    cfg: profile::Pair,
    /// 待機のバックアップとして待っている中身。引き継いだあとも、メインへ戻すか人が止めるまで持つ。
    standby: Option<Session>,
    /// 窓から受け取った戻りの映像の様子と、受け取った時刻。
    return_seen: Option<(Duration, ReturnSeen)>,
    /// 引き継いで始めようとした最後の時刻。
    last_try: Option<Duration>,
}

/// 始める前に確かめて作ったもの。待機のときは確かめるだけで捨てる。
struct Prepared {
    session: Session,
    profile: Profile,
    os: Os,
    encoder: VideoEncoder,
    capture_line: CommandLine,
    monitor_port: u16,
    dests: Vec<DestUnit>,
    keys: Vec<StreamKey>,
    wanted: Vec<String>,
}

pub struct Engine {
    pair: Option<PairState>,
    started: Instant,
    started_wall: SystemTime,
    ffmpeg: PathBuf,
    runtime_dir: PathBuf,
    keys: Arc<dyn KeySource>,
    events: Sender<Event>,
    running: Option<Running>,
    quitting: bool,
    /// FFmpeg の出力のファイル（#13）。
    ffmpeg_log: Arc<FfmpegLog>,
}

/// `unit` 番目の配信先の送り出し。取り込み・圧縮は進み具合を使わないので番号を持たない。
fn log(message: impl std::fmt::Display) {
    eprintln!("livecarrier-sender: {message}");
}

impl Engine {
    pub fn new(
        ffmpeg: PathBuf,
        runtime_dir: PathBuf,
        keys: Arc<dyn KeySource>,
        events: Sender<Event>,
        ffmpeg_log: Arc<FfmpegLog>,
    ) -> Self {
        Self {
            ffmpeg_log,
            pair: None,
            started: Instant::now(),
            started_wall: SystemTime::now(),
            ffmpeg,
            runtime_dir,
            keys,
            events,
            running: None,
            quitting: false,
        }
    }

    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    /// 終えてよいか（終えると言われ、処理が全部終わった）。
    pub fn done(&self) -> bool {
        self.quitting && self.running.is_none()
    }

    /// 送出の最中か（止め終わるまで）、または待機のバックアップとして待っているか（#18）。
    /// 待っているあいだは、窓がなくても送出役を終えない（窓が落ちても引き継げるように）。
    pub fn busy(&self) -> bool {
        self.running.is_some() || self.pair.is_some()
    }

    pub fn handle(&mut self, request: Request) -> Response {
        match request {
            Request::Hello { .. } => Response::Hello {
                protocol: PROTOCOL,
                version: VERSION.to_owned(),
                pid: std::process::id(),
            },
            Request::Start {
                profile,
                encoder,
                fallback,
                devices,
                outputs,
            } => match self.start(profile, encoder, fallback, devices, outputs, false) {
                Ok(()) => Response::Started {},
                Err(reason) => {
                    log(format_args!("did not start: {reason:?}"));
                    Response::Refused { reason }
                }
            },
            Request::Standby {
                profile,
                encoder,
                fallback,
                devices,
                outputs,
                took_over,
            } => match self.standby(profile, encoder, fallback, devices, outputs, took_over) {
                Ok(()) => Response::StandingBy {},
                Err(reason) => {
                    log(format_args!("did not stand by: {reason:?}"));
                    Response::Refused { reason }
                }
            },
            Request::ReturnSeen { seen } => {
                let now = self.now();
                if let Some(p) = self.pair.as_mut() {
                    p.return_seen = Some((now, seen));
                }
                Response::Noted {}
            }
            Request::HandBack {} => match self.hand_back() {
                Ok(()) => Response::Stopping {},
                Err(reason) => Response::Refused { reason },
            },
            Request::StartOutput { output_id } => match self.start_output(&output_id) {
                Ok(()) => Response::Started {},
                Err(reason) => {
                    log(format_args!("did not start {output_id}: {reason:?}"));
                    Response::Refused { reason }
                }
            },
            Request::StopOutput { output_id } => match self.stop_output(&output_id) {
                Ok(()) => Response::Stopping {},
                Err(reason) => Response::Refused { reason },
            },
            Request::Stop {} => {
                self.stop();
                Response::Stopping {}
            }
            Request::Status {} => Response::Status {
                status: Box::new(self.status()),
            },
            Request::Quit {} => {
                self.stop();
                self.quitting = true;
                Response::Bye {}
            }
            // 鍵の保管場所への頼みは、窓とのつながりごとの処理で答える（`keys::answer`）。
            // 鍵の保管場所が待たせても、FFmpeg の見張りを止めないため。ここには来ない
            Request::SaveKey { .. }
            | Request::DeleteKey { .. }
            | Request::KeyState { .. }
            | Request::MoveKey { .. } => Response::BadRequest {},
        }
    }

    /// 送出を始める。`takeover` は待機のバックアップが引き継ぐとき（二重化のつながりはもう開いている）。
    fn start(
        &mut self,
        profile_text: String,
        encoder_name: String,
        fallback: Option<VideoEncoder>,
        devices: Option<Picked>,
        wanted: Vec<String>,
        takeover: bool,
    ) -> Result<(), Refusal> {
        if self.running.is_some() || (!takeover && self.pair.is_some()) {
            return Err(Refusal::AlreadySending);
        }
        let p = self.prepare(profile_text, encoder_name, fallback, devices, wanted)?;
        if !takeover {
            if p.profile.role == Role::BackupStandby {
                return Err(Refusal::UseStandby);
            }
            if let Some(pair) = &p.profile.pair {
                let link = self.open_link(&p.profile.name, pair, p.profile.role)?;
                self.pair = Some(PairState {
                    link,
                    cfg: pair.clone(),
                    standby: None,
                    return_seen: None,
                    last_try: None,
                });
            }
        }
        self.launch(p);
        Ok(())
    }

    /// 待機のバックアップとして待つ（#18）。始めるときと同じことを確かめてから（キーが読めるかも）、知らせを見張る。
    fn standby(
        &mut self,
        profile_text: String,
        encoder_name: String,
        fallback: Option<VideoEncoder>,
        devices: Option<Picked>,
        wanted: Vec<String>,
        took_over: Option<pairing::TakeOver>,
    ) -> Result<(), Refusal> {
        if self.running.is_some() || self.pair.is_some() {
            return Err(Refusal::AlreadySending);
        }
        let p = self.prepare(profile_text, encoder_name, fallback, devices, wanted)?;
        if p.profile.role != Role::BackupStandby {
            return Err(Refusal::NotStandby);
        }
        // 現場ファイルを読むときに、待機のバックアップには `pair` があることを確かめている
        let pair = p.profile.pair.clone().ok_or(Refusal::NotStandby)?;
        let mut link = self.open_link(&p.profile.name, &pair, p.profile.role)?;
        if let Some(t) = took_over {
            // 前の送出役が引き継いでいた：引き継いだまま、すぐに始める
            log("resuming a takeover after the sender restarted");
            link.watch.resume(t);
        }
        let mut session = p.session;
        session.outputs = p.wanted;
        log(format_args!("standing by for {}", session.profile_name));
        self.pair = Some(PairState {
            link,
            cfg: pair,
            standby: Some(session),
            return_seen: None,
            last_try: None,
        });
        Ok(())
    }

    /// 二重化の合言葉を鍵の保管場所から読み、知らせのつながりを開く（#18）。
    fn open_link(
        &self,
        profile_name: &str,
        pair: &profile::Pair,
        role: Role,
    ) -> Result<Link, Refusal> {
        let passphrase = match self.keys.read(profile_name, pairing::PASSPHRASE_REF) {
            Ok(Some(k)) => k,
            Ok(None) => return Err(Refusal::PassphraseMissing),
            Err(problem) => return Err(Refusal::PassphraseUnavailable { problem }),
        };
        let text = passphrase.for_key_store();
        if !pairing::passphrase_ok(text) {
            return Err(Refusal::PassphraseTooShort);
        }
        Link::open(pair, role, text.to_owned())
    }

    /// 引き継いだバックアップが、メインへ戻す（#18）。メインが送れているといま確かめられるときだけ。
    /// 送出を止めて、また待機する。
    fn hand_back(&mut self) -> Result<(), Refusal> {
        let now_ms = self.now().as_millis() as u64;
        let ok = self.pair.as_ref().is_some_and(|p| {
            p.standby.is_some()
                && p.link.watch.took_over().is_some()
                && p.link.watch.peer_gets_through(now_ms)
        });
        if !ok {
            return Err(Refusal::CannotHandBack);
        }
        log("handing back to the main PC");
        if let Some(p) = self.pair.as_mut() {
            // 見張りを最初からにする：メインが送っているのをまた確かめるまで引き継がない
            p.link.watch = pairing::Watch::new(p.link.role(), &p.cfg);
            p.last_try = None;
        }
        self.stop_sending();
        Ok(())
    }

    /// 始める前に、全部を確かめて作る。何も起動しない。
    fn prepare(
        &self,
        profile_text: String,
        encoder_name: String,
        fallback: Option<VideoEncoder>,
        devices: Option<Picked>,
        wanted: Vec<String>,
    ) -> Result<Prepared, Refusal> {
        let os = Os::current().ok_or(Refusal::UnsupportedOs)?;
        let encoder = VideoEncoder::from_id(&encoder_name).ok_or(Refusal::UnknownEncoder)?;
        if encoder.os() != os {
            return Err(Refusal::EncoderNotForOs);
        }
        // 予備の方式は、この方式の決まった予備だけを受け取る（#44）
        if fallback.is_some_and(|f| encoder.fallback() != Some(f)) {
            return Err(Refusal::UnknownEncoder);
        }
        let profile = profile::read(&profile_text).map_err(|problems| Refusal::BadProfile {
            problems: problems.len(),
        })?;
        let outputs = enabled_outputs(&profile);
        if outputs.is_empty() {
            return Err(Refusal::NoOutputs);
        }
        if let Some(unknown) = wanted
            .iter()
            .find(|id| !outputs.iter().any(|o| &o.id == *id))
        {
            return Err(Refusal::UnknownOutput {
                output_id: unknown.clone(),
            });
        }
        self.check_ffmpeg()?;
        // 配信先ごとの受け渡しの口と、最後に監視の口（#14）
        let mut ports = free_ports(outputs.len() + 1).ok_or(Refusal::NoHandoffPort)?;
        let monitor_port = ports.pop().ok_or(Refusal::NoHandoffPort)?;
        let capture_line = capture_with_monitor(
            &profile,
            os,
            encoder,
            devices.as_ref(),
            &ports,
            monitor_port,
        )
        .map_err(|_| Refusal::BadCapture)?;
        let mut dests: Vec<DestUnit> = outputs
            .iter()
            .zip(&ports)
            .map(|(o, &port)| DestUnit {
                id: o.id.clone(),
                label: o.label.clone(),
                output: (*o).clone(),
                port,
                line: None,
                unit: Unit {
                    state: Destination::new(),
                    proc: None,
                    gen: 0,
                },
                congestion: Congestion::new(),
            })
            .collect();
        // 始める配信先の行を、何も起動しないうちに全部作る（キーが1つでも読めなければ始めない）
        let mut keys = Vec::new();
        for d in dests.iter_mut().filter(|d| wanted.contains(&d.id)) {
            let (line, key) = self.forward_line(&profile.name, d)?;
            d.line = Some(line);
            keys.push(key);
        }
        Ok(Prepared {
            session: Session {
                profile_name: profile.name.clone(),
                profile: profile_text,
                encoder: encoder_name,
                fallback,
                devices,
                outputs: Vec::new(),
            },
            profile,
            os,
            encoder,
            capture_line,
            monitor_port,
            dests,
            keys,
            wanted,
        })
    }

    /// 確かめて作ったとおりに起動する。
    fn launch(&mut self, p: Prepared) {
        let Prepared {
            session,
            profile,
            os,
            encoder,
            capture_line,
            monitor_port,
            dests,
            keys,
            wanted,
        } = p;
        let fallback = session.fallback;
        let now = self.now();
        let mut running = Running {
            session,
            began: now,
            capture_line,
            profile,
            os,
            watch: Watch::new(encoder, fallback),
            keys,
            capture: Unit {
                state: Capture::new(),
                proc: None,
                gen: 0,
            },
            monitor_port,
            capture_seen: None,
            dests,
            stopping: false,
            awake: match crate::awake::hold() {
                Ok(a) => Some(a),
                Err(e) => {
                    log(format_args!("could not keep the PC awake: {e}"));
                    None
                }
            },
        };
        log(format_args!(
            "starting {} with {} of {} destination(s)",
            running.session.profile_name,
            wanted.len(),
            running.dests.len()
        ));
        // 送り出しを先に起動して、受け渡しの口で待たせる
        for i in 0..running.dests.len() {
            if running.dests[i].line.is_some() {
                running.session.outputs.push(running.dests[i].id.clone());
                if running.dests[i].unit.state.start(now) == Some(Action::Spawn) {
                    self.spawn_dest(&mut running, i, now);
                }
            }
        }
        if running.capture.state.start(now) == Some(Action::Spawn) {
            self.spawn_capture(&mut running, now);
        }
        self.running = Some(running);
    }

    /// 配信先1つの送り出しの行を、いまのキーで作る。キーは送出を始めるときと、配信先を始めるときにだけ読む。
    fn forward_line(
        &self,
        profile_name: &str,
        d: &DestUnit,
    ) -> Result<(CommandLine, StreamKey), Refusal> {
        let key = match self.keys.read(profile_name, &d.output.key_ref) {
            Ok(Some(k)) => k,
            Ok(None) => {
                return Err(Refusal::KeyMissing {
                    output_id: d.id.clone(),
                })
            }
            Err(problem) => {
                return Err(Refusal::KeyUnavailable {
                    output_id: d.id.clone(),
                    problem,
                })
            }
        };
        let line = forward(&d.output, &key, d.port).map_err(|_| Refusal::BadOutput {
            output_id: d.id.clone(),
        })?;
        Ok((line, key))
    }

    /// 送出の最中に、配信先を1つ始める。もう始めていれば何もしない。
    fn start_output(&mut self, output_id: &str) -> Result<(), Refusal> {
        let now = self.now();
        let mut running = match self.running.take() {
            Some(r) if !r.stopping => r,
            other => {
                self.running = other;
                return Err(Refusal::NotSending);
            }
        };
        let result = self.start_output_in(&mut running, output_id, now);
        self.running = Some(running);
        result
    }

    fn start_output_in(
        &self,
        running: &mut Running,
        output_id: &str,
        now: Duration,
    ) -> Result<(), Refusal> {
        let i = running
            .dests
            .iter()
            .position(|d| d.id == output_id)
            .ok_or_else(|| Refusal::UnknownOutput {
                output_id: output_id.to_owned(),
            })?;
        // 送っている最中なら何もしない。失敗で終わった配信先は、もう一度始められる
        if running.dests[i].unit.state.wanted() {
            return Ok(());
        }
        let (line, key) = self.forward_line(&running.session.profile_name, &running.dests[i])?;
        running.dests[i].line = Some(line);
        if !running.keys.contains(&key) {
            running.keys.push(key);
        }
        if !running.session.outputs.iter().any(|o| o == output_id) {
            running.session.outputs.push(output_id.to_owned());
        }
        log(format_args!("starting {output_id}"));
        if running.dests[i].unit.state.start(now) == Some(Action::Spawn) {
            self.spawn_dest(running, i, now);
        }
        Ok(())
    }

    /// 送出の最中に、配信先を1つ止める。取り込み・圧縮とほかの配信先は止めない。
    fn stop_output(&mut self, output_id: &str) -> Result<(), Refusal> {
        let now = self.now();
        let running = match self.running.as_mut() {
            Some(r) if !r.stopping => r,
            _ => return Err(Refusal::NotSending),
        };
        let d = running
            .dests
            .iter_mut()
            .find(|d| d.id == output_id)
            .ok_or_else(|| Refusal::UnknownOutput {
                output_id: output_id.to_owned(),
            })?;
        running.session.outputs.retain(|o| o != output_id);
        log(format_args!("stopping {output_id}"));
        if d.unit.state.stop(now) == Some(Action::Kill) {
            if let Some(p) = d.unit.proc.as_mut() {
                p.stop();
            }
        }
        Ok(())
    }

    /// 同梱の FFmpeg があり、指紋が固定した値と合うか。
    fn check_ffmpeg(&self) -> Result<(), Refusal> {
        let pinned = pinned::ffmpeg_for_this_build().ok_or(Refusal::FfmpegNotPinned)?;
        check_pinned(&self.ffmpeg, &pinned)
    }

    fn spawn_dest(&self, running: &mut Running, i: usize, now: Duration) {
        let events = self.events.clone();
        let d = &mut running.dests[i];
        d.unit.gen += 1;
        d.congestion.reset();
        let gen = d.unit.gen;
        let Some(line) = d.line.as_ref() else {
            // 行を作ってから始めるので、ここには来ない。来たら起動できなかったことにする
            d.unit.state.spawn_failed(now);
            return;
        };
        log(format_args!(
            "starting the forwarder for {}: {}",
            d.id,
            line.redacted()
        ));
        let sink = self.stderr_sink(&d.id, &running.keys);
        let overruns = self.events.clone();
        let on_stderr = move |text: &str| {
            if is_overrun(text) {
                let _ = overruns.send(Event::Overrun { unit: i, gen });
            }
            sink(text);
        };
        match child::spawn(
            &self.ffmpeg,
            line,
            &self.runtime_dir,
            move |block| {
                let _ = events.send(Event::Progress {
                    unit: i,
                    gen,
                    block,
                });
            },
            on_stderr,
        ) {
            Ok(p) => d.unit.proc = Some(p),
            Err(e) => {
                log(format_args!(
                    "could not start the forwarder for {}: {e}",
                    d.id
                ));
                d.unit.state.spawn_failed(now);
            }
        }
    }

    /// FFmpeg の標準エラーの行を、伏せ字を通して FFmpeg の出力のファイルに書く。
    /// 伏せるキーは、起動するときまでにこの送出で読んだもの全部。
    fn stderr_sink(&self, who: &str, keys: &[StreamKey]) -> impl Fn(&str) + Send + 'static {
        let sink = Arc::clone(&self.ffmpeg_log);
        let who = who.to_owned();
        let keys = keys.to_vec();
        move |text: &str| {
            let refs: Vec<&StreamKey> = keys.iter().collect();
            sink.write(&ffmpeg_log_line(SystemTime::now(), &who, text, &refs));
        }
    }

    fn spawn_capture(&self, running: &mut Running, now: Duration) {
        running.capture_seen = None;
        let c = &mut running.capture;
        c.gen += 1;
        let gen = c.gen;
        let events = self.events.clone();
        log(format_args!(
            "starting the capture: {}",
            running.capture_line.redacted()
        ));
        match child::spawn(
            &self.ffmpeg,
            &running.capture_line,
            &self.runtime_dir,
            move |block| {
                let _ = events.send(Event::CaptureProgress { gen, block });
            },
            self.stderr_sink("capture", &running.keys),
        ) {
            Ok(p) => c.proc = Some(p),
            Err(e) => {
                log(format_args!("could not start the capture: {e}"));
                c.state.spawn_failed(now);
            }
        }
    }

    /// 予備の方式に切り替える（#44）。取り込み・圧縮の行を作り直し、送り直しに使う中身も予備の方式にする。
    /// 行を作れなかったときは（起きないはずだが）切り替えずに続ける。
    fn switch_encoder(&self, running: &mut Running, to: VideoEncoder, now: Duration) {
        let ports: Vec<u16> = running.dests.iter().map(|d| d.port).collect();
        match capture_with_monitor(
            &running.profile,
            running.os,
            to,
            running.session.devices.as_ref(),
            &ports,
            running.monitor_port,
        ) {
            Ok(line) => {
                log(format_args!(
                    "the encoder kept failing; switching from {} to {}",
                    running.session.encoder,
                    to.id()
                ));
                running.capture_line = line;
                running.session.encoder = to.id().to_owned();
                running.session.fallback = None;
                running.capture.state.switched(now);
            }
            Err(e) => log(format_args!("could not switch to {}: {e:?}", to.id())),
        }
    }

    /// 人が止めた（または終える）。送出を止め、待機もやめる。相手へ「止めた」の知らせを送ってから、つながりを閉じる（#18）。
    fn stop(&mut self) {
        if let Some(mut p) = self.pair.take() {
            let now = self.now();
            let wall = self.wall_ms(now);
            for _ in 0..FAREWELL_NOTICES {
                p.link.send(now, wall, false, false, Vec::new());
            }
            log(if p.standby.is_some() {
                "stopped standing by"
            } else {
                "pair: told the other PC that sending stopped"
            });
        }
        self.stop_sending();
    }

    /// 送出を止める（待機はそのまま）。
    fn stop_sending(&mut self) {
        let now = self.now();
        let Some(running) = self.running.as_mut() else {
            return;
        };
        running.stopping = true;
        log("stopping");
        if running.capture.state.stop(now) == Some(Action::Kill) {
            if let Some(p) = running.capture.proc.as_mut() {
                p.stop();
            }
        }
        for d in &mut running.dests {
            if d.unit.state.stop(now) == Some(Action::Kill) {
                if let Some(p) = d.unit.proc.as_mut() {
                    p.stop();
                }
            }
        }
    }

    pub fn progress(&mut self, unit: usize, gen: u64, block: Block) {
        let now = self.now();
        if let Some(d) = self
            .running
            .as_mut()
            .and_then(|r| r.dests.get_mut(unit))
            .filter(|d| d.unit.gen == gen)
        {
            d.unit.state.progress(&block, now);
            d.congestion.progress(&block, now);
        }
    }

    /// 取り込み・圧縮の処理の進み具合（#14）。前に起動した処理のものは使わない。
    pub fn capture_progress(&mut self, gen: u64, block: Block) {
        let now = self.now();
        if let Some(r) = self.running.as_mut().filter(|r| r.capture.gen == gen) {
            r.capture_seen = Some((now, block));
        }
    }

    /// 送り出しの処理で、受け渡しを読む UDP の部品があふれた（#45）。
    pub fn overrun(&mut self, unit: usize, gen: u64) {
        let now = self.now();
        if let Some(d) = self
            .running
            .as_mut()
            .and_then(|r| r.dests.get_mut(unit))
            .filter(|d| d.unit.gen == gen)
        {
            d.congestion.overrun(now);
        }
    }

    /// 時間が進んだ。処理の終わりを見て、中核の決めたとおりに起動・停止する。二重化の知らせも見る（#18）。
    pub fn tick(&mut self) {
        self.tick_running();
        self.tick_pair();
    }

    /// 二重化（#18）：相手の知らせを読み、待機のバックアップなら引き継ぐかを決め、こちらの知らせを送る。
    fn tick_pair(&mut self) {
        let Some(mut p) = self.pair.take() else {
            return;
        };
        let now = self.now();
        let now_ms = now.as_millis() as u64;
        for h in p.link.receive(now_ms) {
            match h {
                Heard::PeerTookOver => log("pair: the backup PC says it took over"),
            }
        }
        let ret = p
            .return_seen
            .filter(|(at, _)| now.saturating_sub(*at) <= RETURN_SEEN_FRESH)
            .map_or(ReturnSeen::Unknown, |(_, r)| r);
        if p.standby.is_some() {
            if let Some(t) = p.link.watch.tick_at(now_ms, self.wall_ms(now), ret) {
                log(format_args!(
                    "pair: taking over ({:?}, return {:?})",
                    t.why, t.return_seen
                ));
            }
        }
        let retry_due = p
            .last_try
            .is_none_or(|t| now.saturating_sub(t) >= TAKEOVER_RETRY);
        if p.link.watch.took_over().is_some() && self.running.is_none() && retry_due {
            if let Some(s) = p.standby.clone() {
                p.last_try = Some(now);
                if let Err(reason) =
                    self.start(s.profile, s.encoder, s.fallback, s.devices, s.outputs, true)
                {
                    log(format_args!(
                        "pair: could not start after taking over: {reason:?}"
                    ));
                }
            }
        }
        let sending = self.running.as_ref().is_some_and(|r| !r.stopping);
        let took_over = sending && p.link.watch.took_over().is_some();
        let outputs = self.notice_outputs(now);
        let wall = self.wall_ms(now);
        p.link.send_due(now, wall, sending, took_over, outputs);
        self.pair = Some(p);
    }

    /// 知らせに書く配信先：始めた配信先（止めていないもの）の状態と、送った量が増えているか。
    fn notice_outputs(&self, now: Duration) -> Vec<OutNotice> {
        let Some(r) = self.running.as_ref().filter(|r| !r.stopping) else {
            return Vec::new();
        };
        r.dests
            .iter()
            .filter_map(|d| {
                let s = &d.unit.state;
                let state = match s.state() {
                    State::Stopped => return None,
                    State::Connecting => OutState::Connecting,
                    State::Sending => OutState::Sending,
                    State::Reconnecting => OutState::Reconnecting,
                    State::Failed(_) => OutState::Failed,
                };
                Some(OutNotice {
                    id: d.id.clone(),
                    state,
                    growing: state == OutState::Sending && s.kbps(now).is_some_and(|k| k > 0),
                })
            })
            .collect()
    }

    /// 二重化の様子（#18）。
    fn pair_status(&self, now: Duration) -> Option<PairStatus> {
        let p = self.pair.as_ref()?;
        let now_ms = now.as_millis() as u64;
        Some(PairStatus {
            role: p.link.role(),
            standby: p.standby.clone(),
            view: p.link.watch.view(now_ms),
            peer_took_over: p.link.watch.peer_took_over(),
            peer_silent_sec: p.link.watch.silent_sec(now_ms),
            return_seen: p
                .return_seen
                .filter(|(at, _)| now.saturating_sub(*at) <= RETURN_SEEN_FRESH)
                .map_or(ReturnSeen::Unknown, |(_, r)| r),
        })
    }

    fn tick_running(&mut self) {
        let now = self.now();
        let Some(mut running) = self.running.take() else {
            return;
        };
        // 取り込み・圧縮
        if let Some(p) = running.capture.proc.as_mut() {
            if let Some((status, tail)) = p.poll() {
                running.capture.proc = None;
                log(format_args!(
                    "the capture ended ({}): {}",
                    describe(status),
                    last_line(&tail, &running.keys)
                ));
                let failed = encoder_failed(
                    tail.iter().map(String::as_str),
                    running.watch.encoder().ffmpeg_name(),
                );
                let ran = now.saturating_sub(running.capture.state.started_at());
                let verdict = running.watch.exited(ran, failed, now);
                let action = running.capture.state.exited(now);
                if let Verdict::Switch(to) = verdict {
                    self.switch_encoder(&mut running, to, now);
                }
                if action == Some(Action::Spawn) {
                    self.spawn_capture(&mut running, now);
                }
            }
        }
        if running.capture.proc.is_none() && running.capture.state.tick(now) == Some(Action::Spawn)
        {
            self.spawn_capture(&mut running, now);
        }
        if running.capture.proc.is_some() {
            running
                .watch
                .running_for(now.saturating_sub(running.capture.state.started_at()));
        }

        // 配信先ごとの送り出し
        for i in 0..running.dests.len() {
            let d = &mut running.dests[i];
            if let Some(p) = d.unit.proc.as_mut() {
                if let Some((status, tail)) = p.poll() {
                    d.unit.proc = None;
                    let exit = classify_exit(tail.iter().map(String::as_str));
                    log(format_args!(
                        "the forwarder for {} ended ({}): {}",
                        d.id,
                        describe(status),
                        last_line(&tail, &running.keys)
                    ));
                    if d.unit.state.exited(exit, now) == Some(Action::Spawn) {
                        self.spawn_dest(&mut running, i, now);
                    }
                }
            }
            let d = &mut running.dests[i];
            d.congestion.tick(now);
            match d.unit.state.tick(now) {
                Some(Action::Spawn) => self.spawn_dest(&mut running, i, now),
                Some(Action::Kill) => {
                    log(format_args!(
                        "restarting the forwarder for {}: nothing was sent for a while",
                        d.id
                    ));
                    if let Some(p) = d.unit.proc.as_mut() {
                        p.stop();
                    }
                }
                None => {}
            }
        }

        let all_ended =
            running.capture.proc.is_none() && running.dests.iter().all(|d| d.unit.proc.is_none());
        if running.stopping && all_ended {
            log("stopped");
            return; // running を片付ける
        }
        self.running = Some(running);
    }

    pub fn status(&self) -> Status {
        let now = self.now();
        match &self.running {
            None => Status {
                session: None,
                on_air_sec: None,
                capture: CaptureView::Stopped,
                destinations: Vec::new(),
                awake: Awake::Off,
                compressing: livecarrier_core::fallback::Compressing::AsStarted,
                out: Default::default(),
                pair: self.pair_status(now),
            },
            Some(r) => Status {
                // 送り直しに使うので、失敗で終わった配信先は「送っていた」に入れない
                session: (!r.stopping).then(|| Session {
                    outputs: r
                        .session
                        .outputs
                        .iter()
                        .filter(|id| {
                            r.dests
                                .iter()
                                .any(|d| &d.id == *id && d.unit.state.wanted())
                        })
                        .cloned()
                        .collect(),
                    ..r.session.clone()
                }),
                on_air_sec: (!r.stopping).then(|| now.saturating_sub(r.began).as_secs()),
                capture: r.capture.state.state().into(),
                destinations: r
                    .dests
                    .iter()
                    .map(|d| {
                        let s = &d.unit.state;
                        DestinationView {
                            id: d.id.clone(),
                            label: d.label.clone(),
                            state: s.state().into(),
                            kbps: s.kbps(now),
                            rate_history: s.rate_history(),
                            dropped_at_ms: s.dropped_at().map(|t| self.wall_ms(t)),
                            // 処理が終わって、立ち上げ直すのを待っているときだけ
                            next_try_sec: s
                                .respawn_at()
                                .filter(|_| d.unit.proc.is_none())
                                .map(|at| at.saturating_sub(now).as_secs_f64().ceil() as u64),
                            tries: s.tries(),
                            // 送れているときだけ。切れている・止めたときは、その状態のほうを出す
                            congested_since_ms: d
                                .congestion
                                .since()
                                .filter(|_| s.state() == State::Sending)
                                .map(|t| self.wall_ms(t)),
                        }
                    })
                    .collect(),
                awake: if r.awake.is_some() {
                    Awake::Held
                } else {
                    Awake::Failed
                },
                compressing: r.watch.view(|t| self.wall_ms(t)),
                out: self.out_view(r, now),
                pair: self.pair_status(now),
            },
        }
    }

    /// 送っている映像の監視の口と、取り込み・圧縮の処理の実測（#14）。
    /// 実測は、処理が動いていて、最後の進み具合が [`CAPTURE_SEEN_FRESH`] より新しいときだけ出す。
    fn out_view(&self, r: &Running, now: Duration) -> OutView {
        let fresh = r
            .capture_seen
            .as_ref()
            .filter(|(at, _)| {
                r.capture.proc.is_some() && now.saturating_sub(*at) <= CAPTURE_SEEN_FRESH
            })
            .map(|(_, b)| b);
        OutView {
            monitor_port: (!r.stopping).then_some(r.monitor_port),
            speed_hundredths: fresh
                .and_then(|b| b.speed)
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(|s| (s * 100.0).round() as u32),
            dropped_frames: fresh.and_then(|b| b.drop_frames),
        }
    }

    /// 送出役の中の時刻を、1970 年からのミリ秒にする。
    fn wall_ms(&self, t: Duration) -> u64 {
        (self.started_wall + t)
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// 標準エラーの最後の行を、伏せ字を通して返す。
fn last_line(tail: &[String], keys: &[StreamKey]) -> livecarrier_core::redact::Redacted {
    let refs: Vec<&StreamKey> = keys.iter().collect();
    redact(tail.last().map_or("", String::as_str), &refs)
}

fn describe(status: Option<std::process::ExitStatus>) -> String {
    match status {
        Some(s) => s.to_string(),
        None => "unknown".to_owned(),
    }
}

/// 受け渡しに使える UDP の口を `n` 個見つける（127.0.0.1 で、OS に空いている番号を選ばせる）。
fn free_ports(n: usize) -> Option<Vec<u16>> {
    let sockets: Vec<UdpSocket> = (0..n)
        .map(|_| UdpSocket::bind(("127.0.0.1", 0)))
        .collect::<Result<_, _>>()
        .ok()?;
    sockets
        .iter()
        .map(|s| s.local_addr().ok().map(|a| a.port()))
        .collect()
}
