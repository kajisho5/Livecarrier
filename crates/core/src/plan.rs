//! 現場ファイルから、送出に使う FFmpeg の行をまとめて組み立てる（#8）。
//!
//! 送る配信先は「使う」になっているものだけ。配信先ごとに受け渡しの口を1つ使い、
//! 取り込み・圧縮の行と送り出しの行で同じ順に並べる。

use crate::args::{capture, forward, ArgsProblem, Os, VideoEncoder};
use crate::check::Picked;
use crate::profile::{Output, Profile};
use crate::redact::{CommandLine, StreamKey};

/// 送出に使う行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub capture: CommandLine,
    pub forwards: Vec<Forward>,
}

/// 1つの配信先の送り出しの行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    pub output_id: String,
    pub label: String,
    pub line: CommandLine,
}

/// 行を作れなかった理由。値（キーや URL）は入れない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanProblem {
    /// 「使う」になっている配信先がない。
    NoOutputs,
    /// 受け渡しの口の数が、送る配信先の数と合わない。
    PortCount,
    /// この配信先のキーが入っていない。
    KeyMissing { output_id: String },
    /// この配信先の送り出しの行を作れない。
    Forward {
        output_id: String,
        problem: ArgsProblem,
    },
    /// 取り込み・圧縮の行を作れない。
    Capture(ArgsProblem),
}

/// 送る配信先（「使う」になっているもの）。並びは現場ファイルの順。
pub fn enabled_outputs(profile: &Profile) -> Vec<&Output> {
    profile.outputs.iter().filter(|o| o.enabled).collect()
}

/// 送る配信先の `id`（[`enabled_outputs`] と同じ順）。
pub fn enabled_ids(profile: &Profile) -> Vec<String> {
    enabled_outputs(profile)
        .iter()
        .map(|o| o.id.clone())
        .collect()
}

/// 行をまとめて作る。`ports` は送る配信先ごとの受け渡しの口（[`enabled_outputs`] と同じ順）。
/// `key_for` は配信先のキーを鍵の保管場所から読む。`picked` は機器の識別（[`capture`] の説明）。
pub fn plan(
    profile: &Profile,
    os: Os,
    encoder: VideoEncoder,
    picked: Option<&Picked>,
    ports: &[u16],
    key_for: impl Fn(&Output) -> Option<StreamKey>,
) -> Result<Plan, PlanProblem> {
    let outputs = enabled_outputs(profile);
    if outputs.is_empty() {
        return Err(PlanProblem::NoOutputs);
    }
    if outputs.len() != ports.len() {
        return Err(PlanProblem::PortCount);
    }
    let mut forwards = Vec::with_capacity(outputs.len());
    for (output, &port) in outputs.iter().zip(ports) {
        let key = key_for(output).ok_or_else(|| PlanProblem::KeyMissing {
            output_id: output.id.clone(),
        })?;
        let line = forward(output, &key, port).map_err(|problem| PlanProblem::Forward {
            output_id: output.id.clone(),
            problem,
        })?;
        forwards.push(Forward {
            output_id: output.id.clone(),
            label: output.label.clone(),
            line,
        });
    }
    let capture = capture(profile, os, encoder, picked, ports).map_err(PlanProblem::Capture)?;
    Ok(Plan { capture, forwards })
}
