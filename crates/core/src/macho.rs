//! macOS の実行ファイル（Mach-O）から、署名の部分を除いた中身を取り出す（#53）。
//!
//! 署名を付け直すと、ファイル全体の SHA-256 は変わる。変わるのは次のところだけなので、
//! それを除いた中身の SHA-256 を固定し、署名を付け直したあとも同じ FFmpeg かを確かめられるようにする。
//!
//! - 署名そのもの（`LC_CODE_SIGNATURE` が指す、ファイルの最後の部分）
//! - `LC_CODE_SIGNATURE` の署名の大きさ（`datasize`）
//! - 署名を含む `__LINKEDIT` の大きさ（`vmsize`、`filesize`）
//!
//! 署名の始まる位置（`dataoff`）は除かない。ここが変わる付け直しは、照合に通らない。
//! 1つの CPU 向けの 64 ビットの Mach-O（リトルエンディアン）だけを読む。署名のないものは読まない
//! （Apple のシリコンの Mac では、署名のない実行ファイルは動かない）。
//!
//! 根拠：https://github.com/apple-oss-distributions/xnu/blob/main/EXTERNAL_HEADERS/mach-o/loader.h
//! （`mach_header_64`、`segment_command_64`、`linkedit_data_command`。2026-12-04 確認）

const MH_MAGIC_64: u32 = 0xfeed_facf;
const HEADER_LEN: usize = 32;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;

/// 読めなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachoProblem {
    /// 1つの CPU 向けの 64 ビットの Mach-O ではない。
    NotThin64,
    /// 途中で切れている、または中の位置がファイルの外を指している。
    Broken,
    /// 署名がない、または2つ以上ある。
    NoSingleSignature,
    /// `__LINKEDIT` がない、または2つ以上ある。
    NoSingleLinkedit,
    /// 署名が、ファイルの最後にある `__LINKEDIT` の中に収まっていない。
    SignatureNotAtEnd,
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, MachoProblem> {
    let s = b.get(at..at + 4).ok_or(MachoProblem::Broken)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn u64_at(b: &[u8], at: usize) -> Result<u64, MachoProblem> {
    let s = b.get(at..at + 8).ok_or(MachoProblem::Broken)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Ok(u64::from_le_bytes(a))
}

/// 署名の部分を除いた中身。署名の始まる位置までのバイト列で、署名の大きさと
/// `__LINKEDIT` の大きさを書いた欄を 0 にしたもの。
pub fn without_signature(bytes: &[u8]) -> Result<Vec<u8>, MachoProblem> {
    if bytes.len() < HEADER_LEN || u32_at(bytes, 0)? != MH_MAGIC_64 {
        return Err(MachoProblem::NotThin64);
    }
    let ncmds = u32_at(bytes, 16)? as usize;
    let sizeofcmds = u32_at(bytes, 20)? as usize;
    let end_of_cmds = HEADER_LEN
        .checked_add(sizeofcmds)
        .filter(|&e| e <= bytes.len())
        .ok_or(MachoProblem::Broken)?;

    // (署名の位置, 大きさ, datasize の欄の位置)
    let mut signature: Option<(usize, usize, usize)> = None;
    let mut signatures = 0;
    // (fileoff, filesize, vmsize の欄の位置, filesize の欄の位置)
    let mut linkedit: Option<(u64, u64, usize, usize)> = None;
    let mut linkedits = 0;

    let mut at = HEADER_LEN;
    for _ in 0..ncmds {
        let cmd = u32_at(bytes, at)?;
        let cmdsize = u32_at(bytes, at + 4)? as usize;
        let next = at
            .checked_add(cmdsize)
            .filter(|&n| cmdsize >= 8 && n <= end_of_cmds)
            .ok_or(MachoProblem::Broken)?;
        match cmd {
            LC_CODE_SIGNATURE => {
                if cmdsize < 16 {
                    return Err(MachoProblem::Broken);
                }
                signatures += 1;
                signature = Some((
                    u32_at(bytes, at + 8)? as usize,
                    u32_at(bytes, at + 12)? as usize,
                    at + 12,
                ));
            }
            LC_SEGMENT_64 => {
                if cmdsize < 72 {
                    return Err(MachoProblem::Broken);
                }
                let name = &bytes[at + 8..at + 24];
                if name.split(|&c| c == 0).next() == Some(b"__LINKEDIT".as_slice()) {
                    linkedits += 1;
                    linkedit = Some((
                        u64_at(bytes, at + 40)?,
                        u64_at(bytes, at + 48)?,
                        at + 32,
                        at + 48,
                    ));
                }
            }
            _ => {}
        }
        at = next;
    }

    let (dataoff, datasize, datasize_field) = match (signatures, signature) {
        (1, Some(s)) => s,
        _ => return Err(MachoProblem::NoSingleSignature),
    };
    let (le_off, le_size, vmsize_field, filesize_field) = match (linkedits, linkedit) {
        (1, Some(l)) => l,
        _ => return Err(MachoProblem::NoSingleLinkedit),
    };
    let len = bytes.len() as u64;
    let sig_end = dataoff
        .checked_add(datasize)
        .ok_or(MachoProblem::SignatureNotAtEnd)? as u64;
    let le_end = le_off
        .checked_add(le_size)
        .ok_or(MachoProblem::SignatureNotAtEnd)?;
    // 署名は __LINKEDIT の中にあり、__LINKEDIT はファイルの最後で終わる
    if dataoff < end_of_cmds || (dataoff as u64) < le_off || sig_end > le_end || le_end != len {
        return Err(MachoProblem::SignatureNotAtEnd);
    }

    let mut out = bytes[..dataoff].to_vec();
    for (field, width) in [(datasize_field, 4), (vmsize_field, 8), (filesize_field, 8)] {
        out[field..field + width].fill(0);
    }
    Ok(out)
}
