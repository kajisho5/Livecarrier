//! 署名の部分を除いた中身の取り出し（#53）。小さな Mach-O を組み立てて確かめる。

use livecarrier_core::macho::{without_signature, MachoProblem};

const LINKEDIT_OFF: usize = 0x1000;
const SIG_OFF: usize = LINKEDIT_OFF + 0x40;

/// ヘッダー、__TEXT、__LINKEDIT、LC_CODE_SIGNATURE を持つ Mach-O。署名は `signature` で、ファイルの最後に置く。
fn macho(code: u8, signature: &[u8]) -> Vec<u8> {
    let mut cmds = Vec::new();
    // __TEXT（中身は 0x20 から LINKEDIT_OFF まで）
    cmds.extend(segment(b"__TEXT", 0, LINKEDIT_OFF as u64));
    // __LINKEDIT（署名の終わりまで）
    let le_size = (SIG_OFF + signature.len() - LINKEDIT_OFF) as u64;
    cmds.extend(segment(b"__LINKEDIT", LINKEDIT_OFF as u64, le_size));
    // LC_CODE_SIGNATURE
    cmds.extend(0x1du32.to_le_bytes());
    cmds.extend(16u32.to_le_bytes());
    cmds.extend((SIG_OFF as u32).to_le_bytes());
    cmds.extend((signature.len() as u32).to_le_bytes());

    let mut b = Vec::new();
    b.extend(0xfeed_facfu32.to_le_bytes());
    b.extend(0x0100_000cu32.to_le_bytes()); // arm64
    b.extend(0u32.to_le_bytes());
    b.extend(2u32.to_le_bytes()); // 実行ファイル
    b.extend(3u32.to_le_bytes()); // ncmds
    b.extend((cmds.len() as u32).to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(cmds);
    b.resize(LINKEDIT_OFF, code);
    b.resize(SIG_OFF, 0x77);
    b.extend(signature);
    b
}

fn segment(name: &[u8], fileoff: u64, filesize: u64) -> Vec<u8> {
    let mut s = Vec::new();
    s.extend(0x19u32.to_le_bytes());
    s.extend(72u32.to_le_bytes());
    let mut n = [0u8; 16];
    n[..name.len()].copy_from_slice(name);
    s.extend(n);
    s.extend((0x1_0000_0000 + fileoff).to_le_bytes()); // vmaddr
    s.extend(filesize.next_multiple_of(0x4000).to_le_bytes()); // vmsize
    s.extend(fileoff.to_le_bytes());
    s.extend(filesize.to_le_bytes());
    s.extend([0u8; 16]); // maxprot, initprot, nsects, flags
    s
}

#[test]
fn signing_again_keeps_the_same_contents() {
    let linker = macho(0xaa, &[1; 40]);
    let adhoc = macho(0xaa, &[2; 300]);
    let developer_id = macho(0xaa, &[3; 9000]);
    let a = without_signature(&linker).unwrap();
    assert_eq!(a, without_signature(&adhoc).unwrap());
    assert_eq!(a, without_signature(&developer_id).unwrap());
    assert_eq!(a.len(), SIG_OFF);
    assert_ne!(linker, adhoc);
}

#[test]
fn changed_code_is_different() {
    let a = without_signature(&macho(0xaa, &[1; 40])).unwrap();
    let mut changed = macho(0xaa, &[1; 40]);
    changed[0x800] ^= 1;
    assert_ne!(a, without_signature(&changed).unwrap());
}

#[test]
fn changed_header_outside_the_size_fields_is_different() {
    let original = macho(0xaa, &[1; 40]);
    let a = without_signature(&original).unwrap();
    let mut changed = original.clone();
    changed[12] = 6; // 実行ファイル → ライブラリ
    assert_ne!(a, without_signature(&changed).unwrap());
}

#[test]
fn data_after_the_signature_is_refused() {
    let mut b = macho(0xaa, &[1; 40]);
    b.extend([0u8; 16]);
    assert_eq!(without_signature(&b), Err(MachoProblem::SignatureNotAtEnd));
}

#[test]
fn other_files_are_refused() {
    assert_eq!(
        without_signature(b"MZ\x90\x00"),
        Err(MachoProblem::NotThin64)
    );
    // 複数の CPU 向け（fat）
    let mut fat = vec![0xca, 0xfe, 0xba, 0xbe];
    fat.resize(64, 0);
    assert_eq!(without_signature(&fat), Err(MachoProblem::NotThin64));
    let full = macho(0xaa, &[1; 40]);
    assert_eq!(without_signature(&full[..100]), Err(MachoProblem::Broken));
}

#[test]
fn unsigned_is_refused() {
    let mut b = macho(0xaa, &[1; 40]);
    // LC_CODE_SIGNATURE を別の種類（LC_UUID ではない、使われていない番号）に変える
    let at = 32 + 72 * 2;
    b[at..at + 4].copy_from_slice(&0x7fu32.to_le_bytes());
    assert_eq!(without_signature(&b), Err(MachoProblem::NoSingleSignature));
}
