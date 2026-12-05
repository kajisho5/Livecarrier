//! Windows だけで使う部品（#43）。
//!
//! - 名前付きパイプ：ほかの PC からの接続を断り（`PIPE_REJECT_REMOTE_CLIENTS`）、権限はいまの利用者と
//!   SYSTEM だけにして、ネットワーク越しの利用者は拒む。既定の権限は Everyone に読み取りを許すため使わない。
//!   https://learn.microsoft.com/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew
//!   https://learn.microsoft.com/windows/win32/ipc/named-pipe-security-and-access-rights
//! - ジョブ：送出役が自分を `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` のジョブに入れる。子の FFmpeg も同じジョブに入り、
//!   送出役が消えてジョブの最後のハンドルが閉じると、OS が子を止める。
//!   https://learn.microsoft.com/windows/win32/procthread/job-objects

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, WaitNamedPipeW,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// 子の処理に窓（コンソール）を出させない。
pub const CREATE_NO_WINDOW: u32 = windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
/// 子の処理を、親とは別の Ctrl+C の組にする。
pub const CREATE_NEW_PROCESS_GROUP: u32 =
    windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

/// 閉じ忘れないハンドル。
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: 自分で開いたハンドルを1回だけ閉じる
        unsafe { CloseHandle(self.0) };
    }
}

/// いまの利用者の SID（`S-1-5-21-...` の形）。
pub fn current_user_sid() -> io::Result<String> {
    // SAFETY: どの呼び出しも、ここで用意した大きさの領域と、成功を確かめたハンドルだけを渡す
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(last_error());
        }
        let token = Owned(token);
        let mut len = 0u32;
        GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut len);
        if len == 0 {
            return Err(last_error());
        }
        // TOKEN_USER の並びに合わせるため、u64 の並びで領域を取る
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        if GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) == 0 {
            return Err(last_error());
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut text: *mut u16 = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(last_error());
        }
        let n = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = OsString::from_wide(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        sid.into_string()
            .map_err(|_| io::Error::other("the user SID is not text"))
    }
}

/// 送出役を、送出役が消えたら中の処理も止まるジョブに入れる。以後に起動する FFmpeg も同じジョブに入る。
/// ジョブのハンドルは閉じない（送出役が消えたときに OS が閉じる）。
pub fn kill_children_with_me() -> io::Result<()> {
    // SAFETY: 渡す構造体はこの関数の中にあり、大きさを正しく渡す
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(last_error());
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            let e = last_error();
            CloseHandle(job);
            return Err(e);
        }
        if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
            let e = last_error();
            CloseHandle(job);
            return Err(e);
        }
        // job は閉じない
    }
    Ok(())
}

/// 1つの処理だけを入れるジョブ（#14。窓が起動する監視の FFmpeg に使う）。
/// ジョブのハンドルを閉じると（持ち主が落ちたときも）、OS が中の処理を止める。
pub struct Job(HANDLE);

// SAFETY: ハンドルは持ち主の構造体だけが使う
unsafe impl Send for Job {}

impl Job {
    /// 閉じたら中の処理を止めるジョブを作り、`child` を入れる。
    pub fn holding(child: &std::process::Child) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: 渡す構造体はこの関数の中にあり、大きさを正しく渡す。child のハンドルは child が持っている間は有効
        unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(last_error());
            }
            let job = Self(job);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) == 0
            {
                return Err(last_error());
            }
            if AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) == 0 {
                return Err(last_error());
            }
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: 自分で作ったハンドルを一度だけ閉じる
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// パイプの権限：ネットワーク越しの利用者を拒み、SYSTEM といまの利用者だけに許す。
fn pipe_security(sid: &str) -> io::Result<PSECURITY_DESCRIPTOR> {
    let sddl = format!("D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;{sid})");
    let sddl = wide(OsStr::new(&sddl));
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: sddl は 0 で終わる文字列。sd は成功すれば OS が用意した領域を指す（送出役が終わるまで使う）
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(sd)
}

/// 送出役の側の名前付きパイプ。
pub struct PipeListener {
    name: Vec<u16>,
    security: PSECURITY_DESCRIPTOR,
    /// 次の接続を待つパイプ。
    next: HANDLE,
}

// SAFETY: ハンドルと権限の領域は、受け付けの処理（1つのスレッド）だけが使う
unsafe impl Send for PipeListener {}

impl PipeListener {
    /// パイプを作る。同じ名前のパイプがもうあれば（ほかの送出役が動いている）、作らずにエラーを返す。
    pub fn bind(name: &str) -> io::Result<Self> {
        let sid = current_user_sid()?;
        let security = pipe_security(&sid)?;
        let name = wide(OsStr::new(name));
        let next = Self::instance(&name, security, true)?;
        Ok(Self {
            name,
            security,
            next,
        })
    }

    fn instance(name: &[u16], security: PSECURITY_DESCRIPTOR, first: bool) -> io::Result<HANDLE> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: security,
            bInheritHandle: 0,
        };
        let open_mode = PIPE_ACCESS_DUPLEX
            | if first {
                FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                0
            };
        // SAFETY: name は 0 で終わる文字列。attributes はこの呼び出しのあいだ有効
        let h = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                &attributes,
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        Ok(h)
    }

    /// 窓がつなぐのを待つ。つないだら、その接続を返す。
    pub fn accept(&mut self) -> io::Result<File> {
        // SAFETY: self.next は作ったばかりのパイプのハンドル
        let ok = unsafe { ConnectNamedPipe(self.next, null_mut()) };
        // SAFETY: GetLastError は引数を取らない
        if ok == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            return Err(last_error());
        }
        let connected = self.next;
        self.next = Self::instance(&self.name, self.security, false)?;
        // SAFETY: connected は自分のハンドルで、File に渡したあとは File だけが閉じる
        Ok(unsafe { File::from_raw_handle(connected as _) })
    }
}

/// 窓の側から、送出役のパイプにつなぐ。つないだ先の処理が `expected_server` でなければつながない
/// （ほかのプログラムが同じ名前のパイプを先に作っていた場合に、窓の頼みを渡さないため）。
pub fn connect_pipe(name: &str, expected_server: &Path) -> io::Result<File> {
    let wname = wide(OsStr::new(name));
    let file = loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
        {
            Ok(f) => break f,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                // SAFETY: wname は 0 で終わる文字列
                if unsafe { WaitNamedPipeW(wname.as_ptr(), 2000) } == 0 {
                    return Err(last_error());
                }
            }
            Err(e) => return Err(e),
        }
    };
    let server = server_image(&file)?;
    if !same_path(&server, expected_server) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "the sender pipe is served by {}, not by {}",
                server.display(),
                expected_server.display()
            ),
        ));
    }
    Ok(file)
}

/// パイプの向こうの処理の実行ファイル。
fn server_image(pipe: &File) -> io::Result<std::path::PathBuf> {
    use std::os::windows::io::AsRawHandle;
    let mut pid = 0u32;
    // SAFETY: pipe はつないだパイプのハンドル。buf の大きさを len で渡す
    unsafe {
        if GetNamedPipeServerProcessId(pipe.as_raw_handle() as HANDLE, &mut pid) == 0 {
            return Err(last_error());
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(last_error());
        }
        let process = Owned(process);
        let mut buf = vec![0u16; 32 * 1024];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
            == 0
        {
            return Err(last_error());
        }
        Ok(OsString::from_wide(&buf[..len as usize]).into())
    }
}

/// Windows の道のりとして同じか（大文字と小文字、`\\?\` の有無を区別しない）。
fn same_path(a: &Path, b: &Path) -> bool {
    fn norm(p: &Path) -> String {
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let s = p.to_string_lossy().to_lowercase();
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
    }
    norm(a) == norm(b)
}
