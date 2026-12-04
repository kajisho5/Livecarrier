//! 送出役の中身：窓の頼みを受け、FFmpeg を動かし、状態を答える（#8、#43）。
//!
//! 判断（状態の移り変わり、つなぎ直し、行の組み立て）はすべて中核（`livecarrier-core`）を呼ぶ。
//! ここは、中核が「起動して」「止めて」と言ったとおりに処理を動かし、出来事を中核へ渡すだけ。

use crate::child::{self, Proc};
use crate::hash::check_pinned;
use crate::keys::KeySource;
use livecarrier_core::args::{Os, VideoEncoder};
use livecarrier_core::ipc::{
    CaptureView, DestinationView, Refusal, Request, Response, Session, Status, PROTOCOL,
};
use livecarrier_core::pinned;
use livecarrier_core::plan::{enabled_outputs, plan, PlanProblem};
use livecarrier_core::profile;
use livecarrier_core::progress::{classify_exit, Block};
use livecarrier_core::redact::{redact, CommandLine, StreamKey};
use livecarrier_core::state::{Action, Capture, Destination};
use livecarrier_core::VERSION;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 送出役のなかの出来事。
pub enum Event {
    /// 窓からの頼み。答えは `reply` へ送る。
    Request {
        request: Request,
        reply: Sender<Response>,
    },
    /// 送り出しの処理の進み具合。
    Progress { unit: usize, gen: u64, block: Block },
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
    line: CommandLine,
    proc: Option<Proc>,
    /// 何回目に起動した処理か。前の処理の進み具合を取り違えないため。
    gen: u64,
}

struct DestUnit {
    id: String,
    label: String,
    unit: Unit<Destination>,
}

struct Running {
    session: Session,
    /// 伏せ字に使うキー。
    keys: Vec<StreamKey>,
    capture: Unit<Capture>,
    dests: Vec<DestUnit>,
    /// 利用者が止めた。処理が全部終わったら片付ける。
    stopping: bool,
}

pub struct Engine {
    started: Instant,
    ffmpeg: PathBuf,
    runtime_dir: PathBuf,
    keys: Arc<dyn KeySource>,
    events: Sender<Event>,
    running: Option<Running>,
    quitting: bool,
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
    ) -> Self {
        Self {
            started: Instant::now(),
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

    /// 送出の最中か（止め終わるまで）。
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    pub fn handle(&mut self, request: Request) -> Response {
        match request {
            Request::Hello { .. } => Response::Hello {
                protocol: PROTOCOL,
                version: VERSION.to_owned(),
                pid: std::process::id(),
            },
            Request::Start { profile, encoder } => match self.start(profile, encoder) {
                Ok(()) => Response::Started {},
                Err(reason) => {
                    log(format_args!("did not start: {reason:?}"));
                    Response::Refused { reason }
                }
            },
            Request::Stop {} => {
                self.stop();
                Response::Stopping {}
            }
            Request::Status {} => Response::Status {
                status: self.status(),
            },
            Request::Quit {} => {
                self.stop();
                self.quitting = true;
                Response::Bye {}
            }
            // 鍵の保管場所への頼みは、窓とのつながりごとの処理で答える（`keys::answer`）。
            // 鍵の保管場所が待たせても、FFmpeg の見張りを止めないため。ここには来ない
            Request::SaveKey { .. } | Request::DeleteKey { .. } | Request::KeyState { .. } => {
                Response::BadRequest {}
            }
        }
    }

    fn start(&mut self, profile_text: String, encoder_name: String) -> Result<(), Refusal> {
        if self.running.is_some() {
            return Err(Refusal::AlreadySending);
        }
        let os = Os::current().ok_or(Refusal::UnsupportedOs)?;
        let encoder =
            VideoEncoder::from_ffmpeg_name(&encoder_name).ok_or(Refusal::UnknownEncoder)?;
        if encoder.os() != os {
            return Err(Refusal::EncoderNotForOs);
        }
        let profile = profile::read(&profile_text).map_err(|problems| Refusal::BadProfile {
            problems: problems.len(),
        })?;
        self.check_ffmpeg()?;
        let count = enabled_outputs(&profile).len();
        if count == 0 {
            return Err(Refusal::NoOutputs);
        }
        let ports = free_ports(count).ok_or(Refusal::NoHandoffPort)?;
        // キーは始めるときに1回だけ読む。送出の最中に保存し直したキーは、次に始めるときから使う
        let mut found: HashMap<String, StreamKey> = HashMap::new();
        for o in enabled_outputs(&profile) {
            match self.keys.read(&profile.name, &o.key_ref) {
                Ok(Some(k)) => {
                    found.insert(o.key_ref.clone(), k);
                }
                Ok(None) => {}
                Err(problem) => {
                    return Err(Refusal::KeyUnavailable {
                        output_id: o.id.clone(),
                        problem,
                    })
                }
            }
        }
        let plan = plan(&profile, os, encoder, &ports, |o| {
            found.get(&o.key_ref).cloned()
        })
        .map_err(|p| match p {
            PlanProblem::NoOutputs => Refusal::NoOutputs,
            PlanProblem::PortCount => Refusal::NoHandoffPort,
            PlanProblem::KeyMissing { output_id } => Refusal::KeyMissing { output_id },
            PlanProblem::Forward { output_id, .. } => Refusal::BadOutput { output_id },
            PlanProblem::Capture(_) => Refusal::BadCapture,
        })?;
        let keys: Vec<StreamKey> = found.into_values().collect();
        let now = self.now();
        let mut running = Running {
            session: Session {
                profile_name: profile.name.clone(),
                profile: profile_text,
                encoder: encoder_name,
            },
            keys,
            capture: Unit {
                state: Capture::new(),
                line: plan.capture,
                proc: None,
                gen: 0,
            },
            dests: plan
                .forwards
                .into_iter()
                .map(|f| DestUnit {
                    id: f.output_id,
                    label: f.label,
                    unit: Unit {
                        state: Destination::new(),
                        line: f.line,
                        proc: None,
                        gen: 0,
                    },
                })
                .collect(),
            stopping: false,
        };
        log(format_args!(
            "starting {} with {} destination(s)",
            running.session.profile_name,
            running.dests.len()
        ));
        // 送り出しを先に起動して、受け渡しの口で待たせる
        for i in 0..running.dests.len() {
            if running.dests[i].unit.state.start(now) == Some(Action::Spawn) {
                self.spawn_dest(&mut running, i, now);
            }
        }
        if running.capture.state.start(now) == Some(Action::Spawn) {
            self.spawn_capture(&mut running, now);
        }
        self.running = Some(running);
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
        let gen = d.unit.gen;
        log(format_args!(
            "starting the forwarder for {}: {}",
            d.id,
            d.unit.line.redacted()
        ));
        match child::spawn(
            &self.ffmpeg,
            &d.unit.line,
            &self.runtime_dir,
            move |block| {
                let _ = events.send(Event::Progress {
                    unit: i,
                    gen,
                    block,
                });
            },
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

    fn spawn_capture(&self, running: &mut Running, now: Duration) {
        let c = &mut running.capture;
        c.gen += 1;
        log(format_args!("starting the capture: {}", c.line.redacted()));
        match child::spawn(&self.ffmpeg, &c.line, &self.runtime_dir, |_| {}) {
            Ok(p) => c.proc = Some(p),
            Err(e) => {
                log(format_args!("could not start the capture: {e}"));
                c.state.spawn_failed(now);
            }
        }
    }

    fn stop(&mut self) {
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
        }
    }

    /// 時間が進んだ。処理の終わりを見て、中核の決めたとおりに起動・停止する。
    pub fn tick(&mut self) {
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
                if running.capture.state.exited(now) == Some(Action::Spawn) {
                    self.spawn_capture(&mut running, now);
                }
            }
        }
        if running.capture.proc.is_none() && running.capture.state.tick(now) == Some(Action::Spawn)
        {
            self.spawn_capture(&mut running, now);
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
        match &self.running {
            None => Status {
                session: None,
                capture: CaptureView::Stopped,
                destinations: Vec::new(),
            },
            Some(r) => Status {
                session: (!r.stopping).then(|| r.session.clone()),
                capture: r.capture.state.state().into(),
                destinations: r
                    .dests
                    .iter()
                    .map(|d| DestinationView {
                        id: d.id.clone(),
                        label: d.label.clone(),
                        state: d.unit.state.state().into(),
                    })
                    .collect(),
            },
        }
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
