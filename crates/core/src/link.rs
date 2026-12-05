//! 窓から見た送出役とのつながり（#43、設計書 7.7）。
//!
//! 送出役が落ちたら、窓が送出役を立ち上げ直して、送っていた中身を送り直す。
//! 途切れた時刻と秒数を記録に残すために、ここで測る。つなぎ方（パイプ・ソケット）は呼び出し側が受け持つ。

use crate::ipc::{Session, Status};
use std::time::Duration;

/// 呼び出し側にしてほしいこと。
#[derive(Debug, Clone, PartialEq)]
pub enum LinkAction {
    /// この中身で、送出を始め直すよう送出役に頼む。
    Resend(Session),
    /// 送出が途切れていた。`lost_at` は送出役が見えなくなった時刻、`seconds` は戻るまでの秒数。
    RecordGap { lost_at: Duration, seconds: f64 },
}

/// 送出役とのつながり。時刻は外から渡す。
#[derive(Debug, Clone, Default)]
pub struct Link {
    /// 送っていたい中身（利用者が始めてから止めるまで）。
    wanted: Option<Session>,
    /// 前に受け取った状態で、送出中の配信先があったか。
    was_sending: bool,
    /// 送出中に送出役が見えなくなった時刻。
    lost_at: Option<Duration>,
}

impl Link {
    pub fn new() -> Self {
        Self::default()
    }

    /// 利用者が始めた。
    pub fn user_started(&mut self, session: Session) {
        self.wanted = Some(session);
    }

    /// 利用者が送出の最中に配信先を1つ始めた。送出役を立ち上げ直したときに、これも送り直す。
    pub fn user_started_output(&mut self, output_id: &str) {
        if let Some(w) = self.wanted.as_mut() {
            if !w.outputs.iter().any(|o| o == output_id) {
                w.outputs.push(output_id.to_owned());
            }
        }
    }

    /// 利用者が送出の最中に配信先を1つ止めた。
    pub fn user_stopped_output(&mut self, output_id: &str) {
        if let Some(w) = self.wanted.as_mut() {
            w.outputs.retain(|o| o != output_id);
        }
    }

    /// 利用者が止めた。送り直さず、途切れも数えない。
    pub fn user_stopped(&mut self) {
        self.wanted = None;
        self.lost_at = None;
        self.was_sending = false;
    }

    /// 送出役が見えなくなった（つながりが切れた、答えが来ない）。
    pub fn lost(&mut self, now: Duration) {
        if self.was_sending && self.lost_at.is_none() {
            self.lost_at = Some(now);
        }
        self.was_sending = false;
    }

    /// 送出役から状態を受け取った。つないだ直後の最初の状態もここに渡す。
    pub fn status(&mut self, status: &Status, now: Duration) -> Vec<LinkAction> {
        let mut actions = Vec::new();
        // 待機のバックアップ（#18）の送出は、送出役が引き継いで始め、メインへ戻すと止める。窓が送りたいものではない。
        // 送出役を立ち上げ直したときは、窓が待ち直す（引き継いでいたら、引き継いだまま）。ここで送り直すと、
        // 戻したあとも始め直しを頼み続けてしまう
        let standing_by = status.pair.as_ref().is_some_and(|p| p.standby.is_some());
        match (&status.session, &self.wanted) {
            _ if standing_by => self.wanted = None,
            // 送出役が送っている。窓を開き直したときは、ここで中身を覚える
            (Some(session), _) => self.wanted = Some(session.clone()),
            // 送っていたいのに、送出役は送っていない（立ち上げ直した送出役）
            (None, Some(session)) => actions.push(LinkAction::Resend(session.clone())),
            (None, None) => {}
        }
        if status.any_sending() {
            self.was_sending = true;
            if let Some(lost_at) = self.lost_at.take() {
                actions.push(LinkAction::RecordGap {
                    lost_at,
                    seconds: now.saturating_sub(lost_at).as_secs_f64(),
                });
            }
        } else {
            self.was_sending = false;
        }
        actions
    }
}
