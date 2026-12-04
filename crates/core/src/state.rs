//! 配信先ごとの状態の移り変わり（設計書 7.3・7.4、イシュー #7）。
//!
//! 1つの配信先の送り出しの処理について、出来事（開始・停止・進み具合・処理の終わり・時間の経過）を受け取り、
//! 状態を決めて、起動・停止をどうするか（[`Action`]）を返す。処理を実際に起動・停止するのは呼び出し側。
//! 時刻は外から渡す（ある時点からの経過時間）。テストで時間を進められるようにするため。
//!
//! - 「送出中」は、進み具合の `total_size` が増えたときだけ。処理が動いているだけでは「送出中」にしない
//! - 送った量が [`SHOW_STALL`] 増えなければ「つなぎ直し中」と出し、[`RESTART_STALL`] 増えなければ処理を止めて立ち上げ直す
//! - 処理が終わったら、待ち時間（[`crate::retry`]）のあとに立ち上げ直す。回数の上限はない
//! - 配信先がキーを受け付けなかったと確かに分かったときだけ「失敗」にする。止めるのは利用者だけ

use crate::progress::{Block, Exit};
use crate::rate::Rate;
use crate::retry::{Backoff, RESET_AFTER};
use std::time::Duration;

/// 送った量がこの長さ増えなければ、「送出中」から「つなぎ直し中」にする（#7 で決定。実機 #19 で見直す）。
pub const SHOW_STALL: Duration = Duration::from_secs(3);
/// 送った量がこの長さ増えなければ、送り出しの処理を止めて立ち上げ直す（#7 で決定。実機 #19 で見直す）。
pub const RESTART_STALL: Duration = Duration::from_secs(10);

/// 設計書 7.3 の5つの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 送っていない。
    Stopped,
    /// つなぎに行っている（始めてから、まだ送れていない）。
    Connecting,
    /// 送れている（送った量が増えている）。
    Sending,
    /// 切れて、戻そうとしている。
    Reconnecting,
    /// あきらめた、または始められなかった。
    Failed(Failure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// 配信先がキーを受け付けなかった（出力から確かに分かった）。
    AuthRejected,
    /// 処理を起動できなかった。
    CouldNotStart,
}

/// 呼び出し側にしてほしいこと。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 送り出しの処理を起動する。
    Spawn,
    /// 送り出しの処理を止める。止まったら [`Destination::exited`] を呼ぶ。
    Kill,
}

/// 1つの配信先。
#[derive(Debug, Clone)]
pub struct Destination {
    state: State,
    /// 利用者が送りたいと言っている。
    wanted: bool,
    /// 処理が動いている（起動を頼んでから、終わりを受け取るまで）。
    running: bool,
    /// 止めるように頼んだあと、終わりを待っている。
    killing: bool,
    backoff: Backoff,
    respawn_at: Option<Duration>,
    last_size: Option<u64>,
    /// 送った量が最後に増えた時刻（増えていなければ処理を起動した時刻）。
    last_growth: Duration,
    /// 続けて送れ始めた時刻。
    sending_since: Option<Duration>,
    /// 「送出中」から外れた時刻（切れた時刻）。また送れたら消す。
    dropped_at: Option<Duration>,
    /// 始めてから、または切れてから、FFmpeg を起動した回数（記録の「何回目で戻ったか」、#13）。
    tries: u32,
    /// 実測の速度（#11）。
    rate: Rate,
}

impl Default for Destination {
    fn default() -> Self {
        Self::new()
    }
}

impl Destination {
    pub fn new() -> Self {
        Self {
            state: State::Stopped,
            wanted: false,
            running: false,
            killing: false,
            backoff: Backoff::new(),
            respawn_at: None,
            last_size: None,
            last_growth: Duration::ZERO,
            sending_since: None,
            dropped_at: None,
            tries: 0,
            rate: Rate::new(),
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// 利用者が送りたいと言っているか（始めて、まだ止めておらず、失敗で終わってもいない）。
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// 切れた時刻（「送出中」から外れて、まだ戻っていないときだけ）。
    pub fn dropped_at(&self) -> Option<Duration> {
        self.dropped_at
    }

    /// 始めてから、または最後に切れてから、FFmpeg を起動した回数。
    /// 「送出中」に戻ったときに読めば、何回目の起動で戻ったかが分かる。
    /// 止まった処理が自分で送り直し始めたときは 0 のまま（起動し直さずに戻った）。
    pub fn tries(&self) -> u32 {
        self.tries
    }

    /// 実測の速度（kbps）。利用者が送りたいと言っていなければ `None`。
    /// 処理が動いていなければ 0（送っていないと分かっている）。起動した直後で測れなければ `None`。
    pub fn kbps(&self, now: Duration) -> Option<u32> {
        if !self.wanted {
            None
        } else if !self.running {
            Some(0)
        } else {
            self.rate.kbps(now)
        }
    }

    /// 1 秒ごとの実測の速度（kbps）。古い順。
    pub fn rate_history(&self) -> Vec<u32> {
        self.rate.history()
    }

    /// 「送出中」から外れた。
    fn drop_now(&mut self, now: Duration) {
        if self.state == State::Sending {
            self.dropped_at = Some(now);
            self.tries = 0;
        }
    }

    /// 次に立ち上げ直す時刻（待っているときだけ）。
    pub fn respawn_at(&self) -> Option<Duration> {
        self.respawn_at
    }

    fn spawn(&mut self, now: Duration) -> Option<Action> {
        self.running = true;
        self.killing = false;
        self.respawn_at = None;
        self.last_size = None;
        self.last_growth = now;
        self.sending_since = None;
        self.tries = self.tries.saturating_add(1);
        self.rate.restart();
        Some(Action::Spawn)
    }

    /// 利用者が始めた。
    pub fn start(&mut self, now: Duration) -> Option<Action> {
        if self.wanted {
            return None;
        }
        self.wanted = true;
        self.backoff.reset();
        self.state = State::Connecting;
        self.dropped_at = None;
        self.tries = 0;
        self.rate.clear();
        if self.running {
            // 止めている途中なら、終わったあとに立ち上げる
            self.respawn_at = Some(now);
            return None;
        }
        self.spawn(now)
    }

    /// 利用者が止めた。止めるのは利用者だけ。
    pub fn stop(&mut self, _now: Duration) -> Option<Action> {
        self.wanted = false;
        self.state = State::Stopped;
        self.respawn_at = None;
        self.sending_since = None;
        self.dropped_at = None;
        self.rate.clear();
        if self.running && !self.killing {
            self.killing = true;
            Some(Action::Kill)
        } else {
            None
        }
    }

    /// 処理を起動できなかった。
    pub fn spawn_failed(&mut self, _now: Duration) {
        self.running = false;
        self.killing = false;
        if self.wanted {
            self.wanted = false;
            self.state = State::Failed(Failure::CouldNotStart);
        }
    }

    /// 進み具合のまとまりを受け取った。
    pub fn progress(&mut self, block: &Block, now: Duration) {
        if !self.running || !self.wanted {
            return;
        }
        let Some(size) = block.total_size else {
            return; // 分からない。増えたとは見なさない
        };
        self.rate.sample(size, now);
        let grew = match self.last_size {
            Some(last) => size > last,
            None => size > 0,
        };
        self.last_size = Some(size);
        if !grew {
            return;
        }
        self.last_growth = now;
        if self.state != State::Sending {
            self.state = State::Sending;
            self.sending_since = Some(now);
            self.dropped_at = None;
        }
        if let Some(since) = self.sending_since {
            if now.saturating_sub(since) >= RESET_AFTER {
                self.backoff.reset();
            }
        }
    }

    /// 処理が終わった。
    pub fn exited(&mut self, exit: Exit, now: Duration) -> Option<Action> {
        self.running = false;
        self.killing = false;
        self.sending_since = None;
        if !self.wanted {
            self.state = State::Stopped;
            return None;
        }
        if self.respawn_at.is_some() {
            // 止めている途中に、利用者がもう一度始めた。前の処理の終わり方は見ない
            return self.spawn(now);
        }
        self.drop_now(now);
        if exit == Exit::AuthRejected {
            self.wanted = false;
            self.respawn_at = None;
            self.state = State::Failed(Failure::AuthRejected);
            return None;
        }
        self.state = State::Reconnecting;
        self.respawn_at = Some(now + self.backoff.next_delay());
        None
    }

    /// 時間が進んだ。ふだんは進み具合と同じくらいの間隔（0.5 秒ほど）で呼ぶ。
    pub fn tick(&mut self, now: Duration) -> Option<Action> {
        if self.wanted {
            self.rate.tick(now, self.running);
        }
        if self.running {
            if !self.wanted || self.killing {
                return None;
            }
            let quiet = now.saturating_sub(self.last_growth);
            if self.state == State::Sending && quiet >= SHOW_STALL {
                self.drop_now(now);
                self.state = State::Reconnecting;
                self.sending_since = None;
            }
            if quiet >= RESTART_STALL {
                self.killing = true;
                return Some(Action::Kill);
            }
            return None;
        }
        match self.respawn_at {
            Some(at) if self.wanted && now >= at => self.spawn(now),
            _ => None,
        }
    }
}

/// 取り込み・圧縮の処理の状態（#8）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureState {
    /// 動かしていない。
    Stopped,
    /// 動いている。
    Running,
    /// 止まって、立ち上げ直すのを待っている。
    Restarting,
    /// 起動できなかった。
    Failed,
}

/// 取り込み・圧縮の処理。止まったら、つなぎ直しと同じ待ち時間（[`crate::retry`]）のあとに立ち上げ直す。
/// 30 秒続けて動けたら、待ち時間を 1 秒に戻す。止めるのは利用者だけ。
///
/// 立ち上げ直しても失敗し続けるときに予備の方式へ切り替えるのは #44 で足す。
#[derive(Debug, Clone)]
pub struct Capture {
    state: CaptureState,
    wanted: bool,
    running: bool,
    killing: bool,
    backoff: Backoff,
    respawn_at: Option<Duration>,
    started_at: Duration,
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}

impl Capture {
    pub fn new() -> Self {
        Self {
            state: CaptureState::Stopped,
            wanted: false,
            running: false,
            killing: false,
            backoff: Backoff::new(),
            respawn_at: None,
            started_at: Duration::ZERO,
        }
    }

    pub fn state(&self) -> CaptureState {
        self.state
    }

    pub fn respawn_at(&self) -> Option<Duration> {
        self.respawn_at
    }

    fn spawn(&mut self, now: Duration) -> Option<Action> {
        self.running = true;
        self.killing = false;
        self.respawn_at = None;
        self.started_at = now;
        self.state = CaptureState::Running;
        Some(Action::Spawn)
    }

    /// 利用者が始めた。
    pub fn start(&mut self, now: Duration) -> Option<Action> {
        if self.wanted {
            return None;
        }
        self.wanted = true;
        self.backoff.reset();
        if self.running {
            self.respawn_at = Some(now);
            self.state = CaptureState::Restarting;
            return None;
        }
        self.spawn(now)
    }

    /// 利用者が止めた。
    pub fn stop(&mut self, _now: Duration) -> Option<Action> {
        self.wanted = false;
        self.state = CaptureState::Stopped;
        self.respawn_at = None;
        if self.running && !self.killing {
            self.killing = true;
            Some(Action::Kill)
        } else {
            None
        }
    }

    /// 処理を起動できなかった。
    pub fn spawn_failed(&mut self, _now: Duration) {
        self.running = false;
        self.killing = false;
        if self.wanted {
            self.wanted = false;
            self.state = CaptureState::Failed;
        }
    }

    /// 処理が終わった。
    pub fn exited(&mut self, now: Duration) -> Option<Action> {
        self.running = false;
        self.killing = false;
        if !self.wanted {
            self.state = CaptureState::Stopped;
            return None;
        }
        if self.respawn_at.is_some() {
            // 止めている途中に、利用者がもう一度始めた
            return self.spawn(now);
        }
        if now.saturating_sub(self.started_at) >= RESET_AFTER {
            self.backoff.reset();
        }
        self.state = CaptureState::Restarting;
        self.respawn_at = Some(now + self.backoff.next_delay());
        None
    }

    /// 時間が進んだ。
    pub fn tick(&mut self, now: Duration) -> Option<Action> {
        if self.running {
            return None;
        }
        match self.respawn_at {
            Some(at) if self.wanted && now >= at => self.spawn(now),
            _ => None,
        }
    }

    /// 最後に処理を起動した時刻。
    pub fn started_at(&self) -> Duration {
        self.started_at
    }

    /// 予備の方式に切り替えた（#44）。立ち上げ直しを待っているなら、待たずに次の `tick` で起動し、
    /// 待ち時間を最初に戻す（別の方式なので、前の方式の失敗の分を待たない）。
    pub fn switched(&mut self, now: Duration) {
        if self.wanted && !self.running && self.respawn_at.is_some() {
            self.backoff.reset();
            self.respawn_at = Some(now);
        }
    }
}
