//! 配信先ごとの状態とつなぎ直し（#7）。時間は外から進める。

use livecarrier_core::progress::{Block, Exit, Mark};
use livecarrier_core::state::{Action, Destination, Failure, State, RESTART_STALL, SHOW_STALL};
use std::time::Duration;

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

fn sec(v: u64) -> Duration {
    Duration::from_secs(v)
}

fn size(v: Option<u64>) -> Block {
    Block {
        total_size: v,
        mark: Mark::Continue,
        ..Block::default()
    }
}

/// 0.5 秒ごとに送った量を `step` ずつ増やしながら、`until` まで時間を進める。
/// 返すのは最後の量。途中で何かしてほしいと言われたら止まる。
fn send(d: &mut Destination, from: Duration, until: Duration, mut total: u64, step: u64) -> u64 {
    let mut t = from;
    while t < until {
        t += ms(500);
        total += step;
        d.progress(&size(Some(total)), t);
        assert_eq!(d.tick(t), None, "{t:?}");
    }
    total
}

/// 処理が終わってから、立ち上げ直すまでの待ち時間を測る。
fn wait_for_respawn(d: &mut Destination, exited_at: Duration) -> Duration {
    let at = d.respawn_at().expect("待っているはず");
    assert_eq!(d.tick(at - ms(1)), None);
    assert_eq!(d.tick(at), Some(Action::Spawn));
    at - exited_at
}

#[test]
fn start_is_connecting_until_bytes_flow() {
    let mut d = Destination::new();
    assert_eq!(d.state(), State::Stopped);
    assert_eq!(d.start(sec(0)), Some(Action::Spawn));
    assert_eq!(d.state(), State::Connecting);
    // 処理が動いていて進み具合が来ても、量が増えなければ「送出中」にしない
    d.progress(&size(Some(0)), ms(500));
    d.progress(&size(None), ms(1000));
    assert_eq!(d.state(), State::Connecting);
    d.progress(&size(Some(4096)), ms(1500));
    assert_eq!(d.state(), State::Sending);
}

#[test]
fn unknown_size_is_not_sending() {
    let mut d = Destination::new();
    d.start(sec(0));
    for i in 1..=10 {
        d.progress(&size(None), ms(500 * i));
        assert_eq!(d.tick(ms(500 * i)), None);
    }
    assert_eq!(d.state(), State::Connecting);
}

#[test]
fn stall_shows_reconnecting_at_three_seconds_and_restarts_at_ten() {
    let mut d = Destination::new();
    d.start(sec(0));
    let total = send(&mut d, sec(0), sec(5), 0, 1000);
    assert_eq!(d.state(), State::Sending);
    let last_growth = sec(5);
    // 量が増えないまま時間が進む（処理は動いている）
    let mut t = last_growth;
    while t < last_growth + SHOW_STALL - ms(500) {
        t += ms(500);
        d.progress(&size(Some(total)), t);
        assert_eq!(d.tick(t), None);
        assert_eq!(d.state(), State::Sending, "{t:?}");
    }
    t += ms(500);
    assert_eq!(t, last_growth + SHOW_STALL);
    assert_eq!(d.tick(t), None);
    assert_eq!(d.state(), State::Reconnecting);
    while t < last_growth + RESTART_STALL - ms(500) {
        t += ms(500);
        d.progress(&size(Some(total)), t);
        assert_eq!(d.tick(t), None, "{t:?}");
    }
    t += ms(500);
    assert_eq!(d.tick(t), Some(Action::Kill));
    // 止まるのを待つあいだ、もう一度止めろとは言わない
    assert_eq!(d.tick(t + ms(500)), None);
    assert_eq!(d.exited(Exit::Other, t + ms(600)), None);
    assert_eq!(d.state(), State::Reconnecting);
    assert_eq!(wait_for_respawn(&mut d, t + ms(600)), sec(1));
}

#[test]
fn bytes_flowing_again_within_ten_seconds_recovers_without_restart() {
    let mut d = Destination::new();
    d.start(sec(0));
    let total = send(&mut d, sec(0), sec(2), 0, 1000);
    assert_eq!(d.tick(sec(6)), None);
    assert_eq!(d.state(), State::Reconnecting);
    d.progress(&size(Some(total + 1)), sec(7));
    assert_eq!(d.state(), State::Sending);
    assert_eq!(d.tick(sec(11)), None, "量が増えた時刻から数え直す");
}

#[test]
fn connecting_that_never_sends_is_restarted_at_ten_seconds() {
    let mut d = Destination::new();
    d.start(sec(0));
    assert_eq!(d.tick(sec(9)), None);
    assert_eq!(d.state(), State::Connecting);
    assert_eq!(d.tick(sec(10)), Some(Action::Kill));
    assert_eq!(d.exited(Exit::Other, sec(10)), None);
    assert_eq!(d.state(), State::Reconnecting);
}

#[test]
fn disconnects_back_off_then_stay_at_fifteen_seconds_forever() {
    let mut d = Destination::new();
    d.start(sec(0));
    let mut t = sec(0);
    let mut waits = Vec::new();
    for _ in 0..30 {
        t += sec(2);
        assert_eq!(d.exited(Exit::Other, t), None);
        assert_eq!(d.state(), State::Reconnecting);
        let w = wait_for_respawn(&mut d, t);
        waits.push(w.as_secs());
        t += w;
        // 立ち上げ直しても、量が増えるまでは「つなぎ直し中」のまま
        assert_eq!(d.state(), State::Reconnecting);
    }
    assert_eq!(&waits[..6], &[1, 2, 4, 8, 15, 15]);
    assert!(waits[4..].iter().all(|&w| w == 15), "上限の回数はない");
}

#[test]
fn thirty_seconds_of_sending_resets_the_wait() {
    let mut d = Destination::new();
    d.start(sec(0));
    // 3 回切れて、待ち時間が 1, 2, 4 秒と伸びる
    let mut t = sec(0);
    for expected in [1, 2, 4] {
        assert_eq!(d.exited(Exit::Other, t), None);
        assert_eq!(wait_for_respawn(&mut d, t).as_secs(), expected);
        t += sec(expected);
    }
    // 29.5 秒だけ送れてから切れたら、続きの 8 秒
    send(&mut d, t, t + ms(29_500), 0, 1000);
    t += ms(29_500);
    assert_eq!(d.exited(Exit::Other, t), None);
    assert_eq!(wait_for_respawn(&mut d, t).as_secs(), 8);
    t += sec(8);
    // 30 秒続けて送れてから切れたら、1 秒に戻る
    send(&mut d, t, t + sec(31), 0, 1000);
    t += sec(31);
    assert_eq!(d.exited(Exit::Other, t), None);
    assert_eq!(wait_for_respawn(&mut d, t).as_secs(), 1);
}

#[test]
fn sending_time_is_not_carried_over_a_stall() {
    let mut d = Destination::new();
    d.start(sec(0));
    assert_eq!(d.exited(Exit::Other, sec(0)), None);
    wait_for_respawn(&mut d, sec(0)); // 1 秒
                                      // 20 秒送れて、4 秒止まり（つなぎ直し中）、また 15 秒送れて切れる
    let total = send(&mut d, sec(1), sec(21), 0, 1000);
    assert_eq!(d.tick(sec(25)), None);
    assert_eq!(d.state(), State::Reconnecting);
    send(&mut d, sec(25), sec(40), total, 1000);
    assert_eq!(d.exited(Exit::Other, sec(40)), None);
    assert_eq!(
        wait_for_respawn(&mut d, sec(40)).as_secs(),
        2,
        "途中で止まったので、続けて 30 秒は送れていない"
    );
}

#[test]
fn auth_rejected_fails_and_does_not_retry() {
    let mut d = Destination::new();
    d.start(sec(0));
    assert_eq!(d.exited(Exit::AuthRejected, sec(1)), None);
    assert_eq!(d.state(), State::Failed(Failure::AuthRejected));
    assert_eq!(d.respawn_at(), None);
    for s in 1..100 {
        assert_eq!(d.tick(sec(s)), None);
    }
    // 利用者が始め直せば、また試す
    assert_eq!(d.start(sec(100)), Some(Action::Spawn));
    assert_eq!(d.state(), State::Connecting);
}

#[test]
fn spawn_failure_is_reported() {
    let mut d = Destination::new();
    d.start(sec(0));
    d.spawn_failed(sec(0));
    assert_eq!(d.state(), State::Failed(Failure::CouldNotStart));
    assert_eq!(d.tick(sec(60)), None);
}

#[test]
fn user_stop_kills_and_never_retries() {
    let mut d = Destination::new();
    d.start(sec(0));
    send(&mut d, sec(0), sec(3), 0, 1000);
    assert_eq!(d.stop(sec(3)), Some(Action::Kill));
    assert_eq!(d.state(), State::Stopped);
    assert_eq!(d.stop(sec(3)), None, "二度は止めない");
    assert_eq!(d.exited(Exit::Other, sec(4)), None);
    assert_eq!(d.state(), State::Stopped);
    assert_eq!(d.respawn_at(), None);
    for s in 4..120 {
        assert_eq!(d.tick(sec(s)), None);
    }
}

#[test]
fn user_stop_while_waiting_cancels_the_respawn() {
    let mut d = Destination::new();
    d.start(sec(0));
    d.exited(Exit::Other, sec(1));
    assert!(d.respawn_at().is_some());
    assert_eq!(d.stop(sec(1)), None, "処理は動いていない");
    assert_eq!(d.state(), State::Stopped);
    assert_eq!(d.tick(sec(60)), None);
}

#[test]
fn start_again_while_stopping_spawns_after_exit() {
    let mut d = Destination::new();
    d.start(sec(0));
    assert_eq!(d.stop(sec(1)), Some(Action::Kill));
    assert_eq!(d.start(sec(1)), None, "前の処理が終わるのを待つ");
    assert_eq!(d.state(), State::Connecting);
    assert_eq!(d.exited(Exit::Other, sec(2)), Some(Action::Spawn));
    assert_eq!(d.state(), State::Connecting);
}

#[test]
fn progress_after_exit_is_ignored() {
    let mut d = Destination::new();
    d.start(sec(0));
    d.exited(Exit::Other, sec(1));
    d.progress(&size(Some(9999)), sec(1));
    assert_eq!(d.state(), State::Reconnecting);
}

#[test]
fn restarted_process_counts_size_from_zero() {
    let mut d = Destination::new();
    d.start(sec(0));
    send(&mut d, sec(0), sec(3), 50_000, 1000);
    d.exited(Exit::Other, sec(3));
    wait_for_respawn(&mut d, sec(3));
    // 新しい処理は 0 から数える。前の処理より小さくても、増えれば送れている
    d.progress(&size(Some(0)), ms(4500));
    assert_eq!(d.state(), State::Reconnecting);
    d.progress(&size(Some(1316)), sec(5));
    assert_eq!(d.state(), State::Sending);
}

#[test]
fn rate_and_drop_time_follow_what_was_sent() {
    let mut d = Destination::new();
    assert_eq!(d.kbps(sec(0)), None, "not wanted: no rate");
    assert_eq!(d.start(sec(0)), Some(Action::Spawn));
    // 0.5 秒ごとに 375,000 バイト = 6,000 kbps
    let total = send(&mut d, sec(0), sec(10), 0, 375_000);
    assert_eq!(d.state(), State::Sending);
    assert_eq!(d.kbps(sec(10)), Some(6000));
    assert!(d.rate_history().iter().all(|&v| v == 6000));
    assert!(d.rate_history().len() >= 8);
    assert_eq!(d.dropped_at(), None);

    // 増えなくなって SHOW_STALL たてば、その時刻を切れた時刻にする
    let mut t = sec(10);
    while d.state() == State::Sending {
        t += ms(500);
        d.progress(&size(Some(total)), t);
        let _ = d.tick(t);
    }
    assert_eq!(d.state(), State::Reconnecting);
    assert_eq!(d.dropped_at(), Some(t));
    assert!(t >= sec(10) + SHOW_STALL);

    // 処理が終われば、速度は 0（送っていないと分かっている）。切れた時刻は変えない
    assert_eq!(d.exited(Exit::Other, t + ms(100)), None);
    assert_eq!(d.kbps(t + ms(100)), Some(0));
    assert_eq!(d.dropped_at(), Some(t));

    // また送れたら、切れた時刻は消す
    let at = d.respawn_at().unwrap();
    assert_eq!(d.tick(at), Some(Action::Spawn));
    send(&mut d, at, at + sec(2), 0, 375_000);
    assert_eq!(d.state(), State::Sending);
    assert_eq!(d.dropped_at(), None);

    // 利用者が止めたら、速度も並びも消す
    d.stop(at + sec(3));
    assert_eq!(d.kbps(at + sec(3)), None);
    assert!(d.rate_history().is_empty());
}
