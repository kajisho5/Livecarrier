//! 送出中に PC をスリープさせない（#12、設計書 7.5）。
//!
//! 送出役が送り始めるときに OS へ頼み、[`Awake`] を捨てると頼みを取り下げる。送出役が落ちたときも残らないよう、
//! OS の側で片付く方法を使う。
//!
//! - Windows：電源の要求（`PowerCreateRequest`・`PowerSetRequest` の `PowerRequestSystemRequired`）。
//!   https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-powersetrequest
//!   処理が落ちたときに要求が消えることは文書に書かれていない。CI で処理を強制終了し、`powercfg /requests` から
//!   消えることを確かめる（`.github/workflows/build.yml`）
//! - macOS：`/usr/bin/caffeinate -i -w <送出役の番号>` を起動する。`-w` は「その処理が終わったら頼みも取り下げる」
//!   （`man caffeinate`）。送出役が落ちても caffeinate が取り下げる。CI で送出役の代わりの処理を強制終了し、
//!   `pmset -g assertions` から消えることを確かめる
//! - 画面を消さないようにはしない（設計書 7.5 は PC のスリープだけを決めている）

use std::io;

/// スリープを防いでいるあいだ持つもの。捨てると取り下げる。
pub struct Awake {
    _inner: imp::Hold,
}

impl Awake {
    /// 取り下げる（捨てるのと同じ。読む人に分かるように名前を付けた）。
    pub fn release(self) {}
}

/// スリープを防ぐよう OS に頼む。
pub fn hold() -> io::Result<Awake> {
    Ok(Awake {
        _inner: imp::Hold::new()?,
    })
}

#[cfg(windows)]
mod imp {
    use std::io;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Power::{
        PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
    };
    use windows_sys::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
    };

    pub struct Hold(HANDLE);

    impl Hold {
        pub fn new() -> io::Result<Self> {
            // 電源の設定の画面（powercfg /requests）に出る理由
            let mut reason: Vec<u16> = "Livecarrier is sending a live stream"
                .encode_utf16()
                .chain([0])
                .collect();
            let context = REASON_CONTEXT {
                Version: 0, // POWER_REQUEST_CONTEXT_VERSION
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 {
                    SimpleReasonString: reason.as_mut_ptr(),
                },
            };
            // SAFETY: context と reason はこの呼び出しのあいだ生きている
            let handle = unsafe { PowerCreateRequest(&context) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: handle は上で作った電源の要求
            if unsafe { PowerSetRequest(handle, PowerRequestSystemRequired) } == 0 {
                let e = io::Error::last_os_error();
                unsafe { CloseHandle(handle) };
                return Err(e);
            }
            Ok(Self(handle))
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            // SAFETY: self.0 は new で作り、ここでだけ閉じる
            unsafe {
                PowerClearRequest(self.0, PowerRequestSystemRequired);
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::io;
    use std::process::{Child, Command, Stdio};

    pub struct Hold(Child);

    impl Hold {
        pub fn new() -> io::Result<Self> {
            let child = Command::new("/usr/bin/caffeinate")
                .args(["-i", "-w", &std::process::id().to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            Ok(Self(child))
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            // 止めて、終わるのを待つ（残さない）
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use std::io;

    /// 配るのは Windows と macOS だけ。ほかの OS では頼めないことを返す（頼めたとは言わない）。
    pub struct Hold;

    impl Hold {
        pub fn new() -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "preventing sleep is only made for Windows and macOS",
            ))
        }
    }
}
