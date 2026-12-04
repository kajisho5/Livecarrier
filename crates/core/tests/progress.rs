//! 進み具合の読み取り（#7）。見本は同梱の FFmpeg が実際に書いた出力（tests/data/README.md）。

use livecarrier_core::progress::{classify_exit, Block, Exit, Mark, Reader};

fn read(text: &str) -> Vec<Block> {
    let mut r = Reader::new();
    text.lines().filter_map(|l| r.push_line(l)).collect()
}

fn sizes(blocks: &[Block]) -> Vec<Option<u64>> {
    blocks.iter().map(|b| b.total_size).collect()
}

fn marks(blocks: &[Block]) -> Vec<Mark> {
    blocks.iter().map(|b| b.mark).collect()
}

#[test]
fn windows_h264_mf_sample() {
    let b = read(include_str!("data/progress-h264_mf-windows.txt"));
    assert_eq!(
        sizes(&b),
        [1048576, 2097152, 3145728, 3932160, 4233008].map(Some)
    );
    assert_eq!(
        marks(&b),
        [
            Mark::Continue,
            Mark::Continue,
            Mark::Continue,
            Mark::Continue,
            Mark::End
        ]
    );
    assert_eq!(b[0].frame, Some(60));
    assert_eq!(b[0].speed, Some(1.97));
    assert_eq!(b[4].frame, Some(300));
    assert!(b.iter().all(|x| x.broken_lines == 0));
}

#[test]
fn macos_videotoolbox_sample() {
    let b = read(include_str!("data/progress-h264_videotoolbox-macos.txt"));
    assert_eq!(sizes(&b), [524288, 1835008, 3407872, 3906828].map(Some));
    assert_eq!(b.last().unwrap().mark, Mark::End);
    assert_eq!(b[3].speed, Some(2.89));
}

#[test]
fn failed_start_sample_is_unknown_not_zero_time() {
    let b = read(include_str!("data/progress-h264_nvenc-failed-windows.txt"));
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].total_size, Some(0));
    assert_eq!(b[0].frame, Some(0));
    assert_eq!(b[0].out_time_us, None, "N/A は分からない");
    assert_eq!(b[0].speed, None, "N/A は分からない");
    assert_eq!(b[0].mark, Mark::End);
}

#[test]
fn null_output_sample_has_no_size() {
    let b = read(include_str!("data/progress-h264_mf-null-windows-head.txt"));
    assert_eq!(b.len(), 5);
    assert!(b.iter().all(|x| x.total_size.is_none()));
    assert!(b.iter().all(|x| x.mark == Mark::Continue));
    assert_eq!(b[0].out_time_us, Some(1434767));
    assert_eq!(b[0].speed, Some(1.42));
}

#[test]
fn windows_line_endings_are_read() {
    let mut r = Reader::new();
    assert_eq!(r.push_line("total_size=10\r\n"), None);
    let b = r.push_line("progress=continue\r\n").unwrap();
    assert_eq!(b.total_size, Some(10));
    assert_eq!(b.mark, Mark::Continue);
}

#[test]
fn broken_and_unreadable_lines() {
    let b =
        read("frame=1\nthis line has no equals\ntotal_size=abc\nspeed=fast\nprogress=continue\n");
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].broken_lines, 1);
    assert_eq!(b[0].total_size, None, "読めない値は分からない");
    assert_eq!(b[0].speed, None);
    assert_eq!(b[0].frame, Some(1));
}

#[test]
fn unknown_progress_value_and_fresh_blocks() {
    let b = read("total_size=5\nprogress=paused\nframe=2\nprogress=continue\n");
    assert_eq!(b[0].mark, Mark::Unknown);
    assert_eq!(b[0].total_size, Some(5));
    assert_eq!(b[1].total_size, None, "前のまとまりの値を持ち越さない");
    assert_eq!(b[1].frame, Some(2));
}

#[test]
fn half_block_is_not_returned() {
    let mut r = Reader::new();
    assert_eq!(r.push_line("total_size=5"), None);
    assert_eq!(r.push_line("frame=1"), None);
}

#[test]
fn every_exit_is_reconnected_until_signs_are_known() {
    // 見分ける出力の一覧は空のまま始める（#7 で決定）。どの出力も「つなぎ直す」になる
    for line in [
        "[rtmp @ 0x1] Server error: Already publishing",
        "Error opening output rtmp://live.example.invalid/live/****: I/O error",
        "[srt @ 0x1] Connection to srt://ingest.example.invalid:9000 failed: Connection setup failure: connection timed out",
        "",
    ] {
        assert_eq!(classify_exit([line]), Exit::Other, "{line}");
    }
    assert_eq!(classify_exit(std::iter::empty()), Exit::Other);
}
